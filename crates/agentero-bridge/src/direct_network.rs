use futures_util::future::BoxFuture;
use iroh::dns::{BoxIter, DnsError, DnsResolver, NameserverConfig, Resolver, TxtRecordData};
use iroh::endpoint::transports::{FourTuple, PathSelection, PathSelectionContext, PathSelector};
use iroh::Watcher;
use netwatch::interfaces::IpNet;
use netwatch::netmon::Monitor;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

/// Names only a local resolver can know. They are never asked over HTTPS.
const LOCAL_SUFFIXES: [&str; 5] = [".local", ".lan", ".internal", ".home.arpa", ".localhost"];
const HTTPS_TIMEOUT: Duration = Duration::from_millis(900);
const SYSTEM_TIMEOUT: Duration = Duration::from_secs(2);

/// Resolves relay names. A public name is asked over HTTPS first: a proxy's
/// fake-IP DNS would otherwise hide the relay's real address from iroh, and
/// address discovery would fail.
pub(crate) fn relay_dns() -> DnsResolver {
    DnsResolver::custom(RelayDns::new())
}

fn is_local_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    !host.contains('.') || LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix))
}

#[derive(Debug, Clone)]
struct RelayDns {
    https: DnsResolver,
    system: DnsResolver,
}

impl RelayDns {
    fn new() -> Self {
        let https = DnsResolver::builder()
            .add_nameserver_config(
                NameserverConfig::https(Ipv4Addr::new(1, 1, 1, 1).into())
                    .with_tls_server_name("cloudflare-dns.com"),
            )
            .disable_fallback()
            .build();
        Self {
            https,
            system: DnsResolver::new(),
        }
    }

    async fn lookup(&self, host: String, ipv6: bool) -> Result<Vec<IpAddr>, DnsError> {
        async fn resolve(
            resolver: &DnsResolver,
            host: &str,
            timeout: Duration,
            ipv6: bool,
        ) -> Result<Vec<IpAddr>, DnsError> {
            if ipv6 {
                Ok(resolver.lookup_ipv6(host, timeout).await?.collect())
            } else {
                Ok(resolver.lookup_ipv4(host, timeout).await?.collect())
            }
        }

        if !is_local_name(&host) {
            match resolve(&self.https, &host, HTTPS_TIMEOUT, ipv6).await {
                Ok(addrs) => return Ok(addrs),
                Err(error) => log::debug!("Bridge relay DoH failed, using system DNS: {error}"),
            }
        }
        resolve(&self.system, &host, SYSTEM_TIMEOUT, ipv6).await
    }
}

impl Resolver for RelayDns {
    fn lookup_ipv4(&self, host: String) -> BoxFuture<'static, Result<BoxIter<Ipv4Addr>, DnsError>> {
        let resolver = self.clone();
        Box::pin(async move {
            let addrs = resolver.lookup(host, false).await?;
            Ok(Box::new(addrs.into_iter().filter_map(|addr| match addr {
                IpAddr::V4(addr) => Some(addr),
                IpAddr::V6(_) => None,
            })) as BoxIter<_>)
        })
    }

    fn lookup_ipv6(&self, host: String) -> BoxFuture<'static, Result<BoxIter<Ipv6Addr>, DnsError>> {
        let resolver = self.clone();
        Box::pin(async move {
            let addrs = resolver.lookup(host, true).await?;
            Ok(Box::new(addrs.into_iter().filter_map(|addr| match addr {
                IpAddr::V6(addr) => Some(addr),
                IpAddr::V4(_) => None,
            })) as BoxIter<_>)
        })
    }

    fn lookup_txt(
        &self,
        host: String,
    ) -> BoxFuture<'static, Result<BoxIter<TxtRecordData>, DnsError>> {
        let system = self.system.clone();
        Box::pin(async move {
            let records: Vec<_> = system.lookup_txt(host, SYSTEM_TIMEOUT).await?.collect();
            Ok(Box::new(records.into_iter()) as BoxIter<_>)
        })
    }

    fn clear_cache(&self) {
        self.https.clear_cache();
        self.system.clear_cache();
    }

    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(Self::new())
    }
}

#[derive(Debug)]
pub(crate) struct LanFirst(pub Monitor);

fn path_rank(path: &FourTuple, networks: &[IpNet]) -> (u8, Duration) {
    const IPV6_ADVANTAGE: Duration = Duration::from_millis(3);
    let FourTuple::Ip { remote, local } = path else {
        return (u8::from(path.is_relay()) + 1, Duration::ZERO);
    };
    let remote = remote.ip().to_canonical();
    let local = local.map(|ip| ip.to_canonical());
    let on_link = networks.iter().any(|network| match (network, remote) {
        (IpNet::V4(net), IpAddr::V4(remote)) => {
            net.prefix_len() > 0 && local.is_none_or(|ip| ip == net.addr()) && net.contains(&remote)
        }
        (IpNet::V6 { net, .. }, IpAddr::V6(remote)) => {
            net.prefix_len() > 0 && local.is_none_or(|ip| ip == net.addr()) && net.contains(&remote)
        }
        _ => false,
    });
    let bias = if remote.is_ipv6() {
        IPV6_ADVANTAGE
    } else {
        Duration::ZERO
    };
    (u8::from(!on_link), bias)
}

impl PathSelector for LanFirst {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        const SWITCH_THRESHOLD: i128 = Duration::from_millis(5).as_nanos() as i128;
        let state = self.0.interface_state().get();
        let networks: Vec<_> = state
            .interfaces
            .values()
            .filter(|iface| iface.is_up())
            .flat_map(|iface| iface.addrs())
            .collect();
        let mut best = None;
        let mut current = None;
        // iroh registers established QUIC paths and removes abandoned ones.
        for path in ctx.paths() {
            let Some(stats) = path.stats() else {
                continue;
            };
            let (tier, bias) = path_rank(path.network_path(), &networks);
            let rank = (tier, stats.rtt.as_nanos() as i128 - bias.as_nanos() as i128);
            if ctx.current() == Some(path.network_path()) && current.is_none_or(|key| rank < key) {
                current = Some(rank);
            }
            if best.as_ref().is_none_or(|(_, key)| rank < *key) {
                best = Some((path, rank));
            }
        }
        let mut selection = PathSelection::none();
        if let Some((path, (tier, rtt))) = best {
            if current.is_none_or(|(current_tier, current_rtt)| {
                tier < current_tier
                    || (tier == current_tier && rtt + SWITCH_THRESHOLD <= current_rtt)
            }) {
                selection.set(&path);
            }
        }
        selection
    }
}
