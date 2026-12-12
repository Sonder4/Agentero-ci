//! `agentero machine|campaign|run` — the headless side of the Research Lab.
//!
//! Same `agentero_core::features::lab` engine the desktop Experiments panel
//! uses: machine registry, campaigns, runs, metrics, and the automatic
//! `results.table.json` sync. Machines are plain SSH targets (pure SSH, no
//! daemon on the server); the virtual `local` machine runs commands here.
//!
//! @see docs/backend/cli.md §Research Lab

use crate::error::{CliError, ExitCode};
use crate::resolve::{resolve_vault, GlobalOpts};
use agentero_core::features::lab::machines::{
    load_machines, remove_machine, resolve_machine, save_machine, update_machine_hardware,
    MachineConfig, MachineKind, MachineProbe,
};
use agentero_core::features::lab::model::{
    AutonomyMode, CampaignBudget, CampaignKind, MetricDirection, MetricPoint, PrimaryMetric,
    RunDecision,
};
use agentero_core::features::lab::runner::{
    cancel_run, decide_run, poll_run, start_run, tail_run_logs,
};
use agentero_core::features::lab::ssh::{exec_command, probe_machine};
use agentero_core::features::lab::store::{
    CreateCampaignInput, LabStore, ProposeRunInput, UpdateCampaignInput,
};
use agentero_core::time::now_rfc3339_millis;
use clap::{Subcommand, ValueEnum};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum MachineCmd {
    /// List the registered local and SSH servers.
    List,
    /// Probe GPU / CPU / memory / disk over SSH (or locally).
    Probe {
        /// Machine id. Omit to probe every registered machine.
        machine: Option<String>,
    },
    /// Run a command on a server (directory and env activate are applied).
    Exec {
        /// Machine id (default `local`, or `$AGENTERO_MACHINE`).
        #[arg(long)]
        machine: Option<String>,
        /// Override the machine's default working directory.
        #[arg(long)]
        workdir: Option<String>,
        /// Override the machine's env command, e.g. `conda activate pt`.
        #[arg(long)]
        env: Option<String>,
        /// Timeout in seconds (default 120, clamped to 5..=3600).
        #[arg(long, default_value_t = 120)]
        timeout: u64,
        /// Command to run.
        command: String,
    },
    /// Add or update an SSH machine in the global registry.
    Add {
        /// 1..=32 chars, `[a-z0-9_-]`, starts with a letter or digit.
        id: String,
        /// SSH host or `~/.ssh/config` alias.
        #[arg(long)]
        host: String,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long = "identity-file")]
        identity_file: Option<String>,
        #[arg(long = "proxy-jump")]
        proxy_jump: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long = "workdir")]
        default_workdir: Option<String>,
        #[arg(long = "env")]
        env_cmd: Option<String>,
        /// Comma separated tags, e.g. `a100,lab`.
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        #[arg(long, value_delimiter = ',')]
        datasets: Vec<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Remove an SSH machine (the built-in `local` machine cannot be removed).
    Remove { id: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CampaignKindArg {
    /// Compute experiment: remote command + metrics curve.
    Ml,
    /// Lab notebook entry: manual or CSV metrics.
    Eln,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum AutonomyArg {
    /// Manual review only.
    Eln,
    /// Agent proposes, the user approves each run.
    Copilot,
    /// Agent decides within the campaign budget.
    Auto,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum DirectionArg {
    Higher,
    Lower,
}

#[derive(Debug, Subcommand)]
pub enum CampaignCmd {
    /// List experiments in this Vault.
    List,
    /// Show one experiment with its runs.
    Get { campaign: String },
    /// Create a campaign and initialise `results.table.json` + `STUDY.md`.
    Create {
        title: String,
        /// Explicit campaign id instead of the title slug.
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        goal: Option<String>,
        #[arg(long, value_enum, default_value_t = CampaignKindArg::Ml)]
        kind: CampaignKindArg,
        #[arg(long, value_enum, default_value_t = AutonomyArg::Copilot)]
        autonomy: AutonomyArg,
        /// Primary metric name.
        #[arg(long = "metric")]
        metric: Option<String>,
        #[arg(long = "direction", value_enum, default_value_t = DirectionArg::Higher)]
        direction: DirectionArg,
        #[arg(long)]
        baseline: Option<f64>,
        #[arg(long)]
        target: Option<f64>,
        /// Default machine id.
        #[arg(long = "machine")]
        machine: Option<String>,
        /// Allowed machine ids (repeatable).
        #[arg(long = "allowed-machine")]
        allowed_machines: Vec<String>,
        /// Repo path on the server used for Git worktrees.
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        branch: Option<String>,
        /// Env command run before the experiment command.
        #[arg(long = "env")]
        env_cmd: Option<String>,
        #[arg(long)]
        max_runs: Option<u32>,
    },
    /// Update campaign settings (any omitted flag keeps its value).
    Update {
        campaign: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        goal: Option<String>,
        #[arg(long, value_enum)]
        autonomy: Option<AutonomyArg>,
        #[arg(long = "machine")]
        machine: Option<String>,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        branch: Option<String>,
        #[arg(long = "env")]
        env_cmd: Option<String>,
        #[arg(long)]
        max_runs: Option<u32>,
        #[arg(long = "agent-session")]
        agent_session_id: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum DecisionArg {
    Keep,
    Discard,
    Pending,
}

#[derive(Debug, Subcommand)]
pub enum RunCmd {
    /// List runs, optionally filtered by campaign or status.
    List {
        #[arg(long)]
        campaign: Option<String>,
        /// `proposed` | `queued` | `running` | `succeeded` | `failed` | `cancelled`.
        #[arg(long)]
        status: Option<String>,
    },
    /// Queue a new run for review.
    Propose {
        #[arg(long)]
        campaign: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        hypothesis: Option<String>,
        #[arg(long = "machine")]
        machine: Option<String>,
        #[arg(long)]
        workdir: Option<String>,
        #[arg(long)]
        command: Option<String>,
        #[arg(long, default_value_t = 0)]
        gpus: u32,
        /// Run inside a Git worktree (default true; `--worktree false` disables).
        #[arg(long)]
        worktree: Option<bool>,
        /// Extra params as a JSON object.
        #[arg(long)]
        params: Option<String>,
    },
    /// Start a proposed run, or create and start one directly.
    Start {
        #[arg(long)]
        campaign: Option<String>,
        /// Start this existing run instead of creating a new one.
        #[arg(long = "run")]
        run: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        hypothesis: Option<String>,
        #[arg(long = "machine")]
        machine: Option<String>,
        #[arg(long)]
        workdir: Option<String>,
        #[arg(long)]
        command: Option<String>,
        #[arg(long, default_value_t = 0)]
        gpus: u32,
        #[arg(long)]
        worktree: Option<bool>,
        #[arg(long)]
        params: Option<String>,
    },
    /// Show run status and the latest metrics (`--refresh` polls the server once).
    Status {
        #[arg(long)]
        campaign: Option<String>,
        run: String,
        #[arg(long)]
        refresh: bool,
    },
    /// Read the tail of the remote stdout log.
    Logs {
        #[arg(long)]
        campaign: Option<String>,
        run: String,
        #[arg(long, default_value_t = 100)]
        lines: u32,
    },
    /// Cancel a running experiment.
    Cancel {
        #[arg(long)]
        campaign: Option<String>,
        run: String,
    },
    /// Record the review decision; `keep` advances the frontier branch.
    Decide {
        #[arg(long)]
        campaign: Option<String>,
        run: String,
        #[arg(long, value_enum)]
        decision: DecisionArg,
        #[arg(long)]
        summary: Option<String>,
    },
    /// Append metric points to a run by hand (or after parsing a CSV).
    Metric {
        #[arg(long)]
        campaign: String,
        run: String,
        #[arg(long)]
        step: f64,
        /// JSON object of metric name → number.
        #[arg(long)]
        values: String,
    },
}

fn lab_store(globals: &GlobalOpts) -> Result<LabStore, CliError> {
    Ok(LabStore::new(resolve_vault(globals)?))
}

fn vault_opt(globals: &GlobalOpts) -> Result<Option<PathBuf>, CliError> {
    Ok(Some(resolve_vault(globals)?))
}

pub async fn run_machine(cmd: MachineCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    let vault = vault_opt(globals)?;
    let vault_ref = vault.as_deref();
    match cmd {
        MachineCmd::List => {
            let items = load_machines(vault_ref)?;
            Ok(json!({ "items": items }))
        }
        MachineCmd::Probe { machine } => {
            let machines = match machine.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) => vec![resolve_machine(vault_ref, Some(id))?],
                None => load_machines(vault_ref)?,
            };
            let mut probes: Vec<MachineProbe> = Vec::with_capacity(machines.len());
            for cfg in machines {
                let probe = probe_machine(&cfg).await;
                if probe.online {
                    let summary = format_hardware_summary(&probe);
                    if !summary.is_empty() {
                        let _ = update_machine_hardware(&cfg.id, summary);
                    }
                }
                probes.push(probe);
            }
            Ok(json!({ "items": probes }))
        }
        MachineCmd::Exec {
            machine,
            workdir,
            env,
            timeout,
            command,
        } => {
            let cfg = resolve_machine(vault_ref, machine.as_deref())?;
            let out =
                exec_command(&cfg, workdir.as_deref(), env.as_deref(), &command, timeout).await?;
            Ok(serde_json::to_value(out)?)
        }
        MachineCmd::Add {
            id,
            host,
            port,
            identity_file,
            proxy_jump,
            label,
            default_workdir,
            env_cmd,
            tags,
            datasets,
            note,
        } => {
            let saved = save_machine(MachineConfig {
                id,
                label,
                kind: MachineKind::Ssh,
                ssh_host: Some(host),
                port,
                identity_file,
                proxy_jump,
                tags,
                datasets,
                default_workdir,
                env_cmd,
                note,
                color: None,
                hardware: None,
            })?;
            Ok(json!({ "machine": saved }))
        }
        MachineCmd::Remove { id } => {
            let removed = remove_machine(&id)?;
            Ok(json!({ "removed": removed, "id": id }))
        }
    }
}

pub fn run_campaign(cmd: CampaignCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    let store = lab_store(globals)?;
    match cmd {
        CampaignCmd::List => Ok(json!({ "items": store.list_campaigns()? })),
        CampaignCmd::Get { campaign } => {
            let record = store.load_campaign(&campaign)?;
            let runs = store.list_runs(&campaign)?;
            Ok(json!({
                "campaign": record,
                "runs": runs,
                "resultsTable": LabStore::results_table_rel(&campaign),
            }))
        }
        CampaignCmd::Create {
            title,
            id,
            goal,
            kind,
            autonomy,
            metric,
            direction,
            baseline,
            target,
            machine,
            allowed_machines,
            repo,
            branch,
            env_cmd,
            max_runs,
        } => {
            let record = store.create_campaign(CreateCampaignInput {
                id,
                title,
                goal,
                kind: match kind {
                    CampaignKindArg::Ml => CampaignKind::Ml,
                    CampaignKindArg::Eln => CampaignKind::Eln,
                },
                autonomy: match autonomy {
                    AutonomyArg::Eln => AutonomyMode::Eln,
                    AutonomyArg::Copilot => AutonomyMode::Copilot,
                    AutonomyArg::Auto => AutonomyMode::AutoResearch,
                },
                primary_metric: metric.map(|name| PrimaryMetric {
                    name,
                    direction: match direction {
                        DirectionArg::Higher => MetricDirection::Higher,
                        DirectionArg::Lower => MetricDirection::Lower,
                    },
                    baseline,
                    target,
                }),
                default_machine: machine,
                allowed_machines,
                repo_path: repo,
                base_branch: branch,
                env_cmd,
                linked_papers: Vec::new(),
                linked_notes: Vec::new(),
                budget: CampaignBudget {
                    max_runs,
                    max_duration_mins: None,
                },
                locale: None,
            })?;
            Ok(json!({
                "campaign": record,
                "resultsTable": LabStore::results_table_rel(&record.id),
            }))
        }
        CampaignCmd::Update {
            campaign,
            title,
            goal,
            autonomy,
            machine,
            repo,
            branch,
            env_cmd,
            max_runs,
            agent_session_id,
        } => {
            let updated = store.update_campaign(
                &campaign,
                UpdateCampaignInput {
                    title,
                    goal,
                    autonomy: autonomy.map(|value| match value {
                        AutonomyArg::Eln => AutonomyMode::Eln,
                        AutonomyArg::Copilot => AutonomyMode::Copilot,
                        AutonomyArg::Auto => AutonomyMode::AutoResearch,
                    }),
                    default_machine: machine,
                    repo_path: repo,
                    base_branch: branch,
                    env_cmd,
                    agent_session_id,
                    budget: max_runs.map(|value| CampaignBudget {
                        max_runs: Some(value),
                        max_duration_mins: None,
                    }),
                    ..Default::default()
                },
            )?;
            Ok(json!({ "campaign": updated }))
        }
    }
}

pub async fn run_run(cmd: RunCmd, globals: &GlobalOpts) -> Result<Value, CliError> {
    let vault = resolve_vault(globals)?;
    let store = LabStore::new(vault.clone());
    match cmd {
        RunCmd::List { campaign, status } => {
            let mut runs = match campaign.as_deref() {
                Some(id) => store.list_runs(id)?,
                None => store.list_all_runs()?,
            };
            if let Some(wanted) = status {
                runs.retain(|run| run.status.as_str() == wanted);
            }
            Ok(json!({ "items": runs }))
        }
        RunCmd::Propose {
            campaign,
            title,
            hypothesis,
            machine,
            workdir,
            command,
            gpus,
            worktree,
            params,
        } => {
            let run = store.create_run(ProposeRunInput {
                campaign_id: campaign,
                title,
                hypothesis,
                machine_id: machine,
                workdir,
                command,
                gpus,
                use_worktree: worktree.unwrap_or(true),
                params: parse_params(params)?,
            })?;
            Ok(json!({ "run": run }))
        }
        RunCmd::Start {
            campaign,
            run,
            title,
            hypothesis,
            machine,
            workdir,
            command,
            gpus,
            worktree,
            params,
        } => {
            let record = match run {
                Some(id) => {
                    let existing = resolve_run(&store, campaign.as_deref(), &id)?;
                    if existing.status.is_terminal() {
                        return Err(CliError::new(
                            "run_terminal",
                            format!(
                                "Run {} is already {}",
                                existing.id,
                                existing.status.as_str()
                            ),
                            ExitCode::Business,
                        ));
                    }
                    existing
                }
                None => {
                    let campaign_id = campaign.ok_or_else(|| {
                        CliError::usage("run start needs --campaign (or --run <id>)")
                    })?;
                    let title = title.ok_or_else(|| CliError::usage("run start needs --title"))?;
                    store.create_run(ProposeRunInput {
                        campaign_id,
                        title,
                        hypothesis,
                        machine_id: machine,
                        workdir,
                        command,
                        gpus,
                        use_worktree: worktree.unwrap_or(true),
                        params: parse_params(params)?,
                    })?
                }
            };
            let campaign_record = store.load_campaign(&record.campaign_id)?;
            let target = resolve_machine(Some(&vault), Some(&record.machine_id))?;
            let started = start_run(&vault, &target, &campaign_record, record).await?;
            Ok(json!({ "run": started }))
        }
        RunCmd::Status {
            campaign,
            run,
            refresh,
        } => {
            let mut record = resolve_run(&store, campaign.as_deref(), &run)?;
            if refresh && !record.status.is_terminal() {
                let campaign_record = store.load_campaign(&record.campaign_id)?;
                let target = resolve_machine(Some(&vault), Some(&record.machine_id))?;
                let delta = poll_run(&vault, &target, &campaign_record, record).await?;
                record = delta.run;
            }
            let metrics = store.read_metrics(&record.campaign_id, &record.id)?;
            Ok(json!({
                "run": record,
                "metricsCount": metrics.len(),
                "latestMetrics": record.latest_metrics,
                "summary": record.summary,
            }))
        }
        RunCmd::Logs {
            campaign,
            run,
            lines,
        } => {
            let record = resolve_run(&store, campaign.as_deref(), &run)?;
            let target = resolve_machine(Some(&vault), Some(&record.machine_id))?;
            let text = tail_run_logs(&target, &record, lines).await?;
            Ok(json!({
                "runId": record.id,
                "machineId": record.machine_id,
                "text": text,
            }))
        }
        RunCmd::Cancel { campaign, run } => {
            let record = resolve_run(&store, campaign.as_deref(), &run)?;
            let campaign_record = store.load_campaign(&record.campaign_id)?;
            let target = resolve_machine(Some(&vault), Some(&record.machine_id))?;
            let cancelled = cancel_run(&vault, &target, &campaign_record, record).await?;
            Ok(json!({ "run": cancelled }))
        }
        RunCmd::Decide {
            campaign,
            run,
            decision,
            summary,
        } => {
            let record = resolve_run(&store, campaign.as_deref(), &run)?;
            let mut campaign_record = store.load_campaign(&record.campaign_id)?;
            let target = resolve_machine(Some(&vault), Some(&record.machine_id)).ok();
            let updated = decide_run(
                &vault,
                target.as_ref(),
                &mut campaign_record,
                record,
                match decision {
                    DecisionArg::Keep => RunDecision::Keep,
                    DecisionArg::Discard => RunDecision::Discard,
                    DecisionArg::Pending => RunDecision::Pending,
                },
                summary,
            )
            .await?;
            Ok(json!({
                "run": updated,
                "frontierBranch": campaign_record.frontier_branch,
            }))
        }
        RunCmd::Metric {
            campaign,
            run,
            step,
            values,
        } => {
            let mut record = store.load_run(&campaign, &run)?;
            let campaign_record = store.load_campaign(&campaign)?;
            let parsed: Map<String, Value> = serde_json::from_str::<Value>(&values)
                .map_err(|error| {
                    CliError::usage(format!("--values must be a JSON object: {error}"))
                })?
                .as_object()
                .cloned()
                .ok_or_else(|| CliError::usage("--values must be a JSON object"))?;
            let mut metrics = HashMap::new();
            for (name, value) in &parsed {
                if let Some(number) = value.as_f64().filter(|number| number.is_finite()) {
                    metrics.insert(name.clone(), number);
                    record.latest_metrics.insert(name.clone(), number);
                }
            }
            if metrics.is_empty() {
                return Err(CliError::usage(
                    "--values must contain at least one finite number",
                ));
            }
            store.append_metrics(
                &campaign,
                &run,
                &[MetricPoint {
                    step,
                    at: now_rfc3339_millis(),
                    metrics: metrics.clone(),
                }],
            )?;
            store.save_run(&record)?;
            store.sync_run_to_table(&campaign_record, &record)?;
            Ok(json!({ "runId": record.id, "step": step, "metrics": metrics }))
        }
    }
}

fn resolve_run(
    store: &LabStore,
    campaign: Option<&str>,
    run_id: &str,
) -> Result<agentero_core::features::lab::model::RunRecord, CliError> {
    match campaign.map(str::trim).filter(|value| !value.is_empty()) {
        Some(id) => Ok(store.load_run(id, run_id)?),
        None => Ok(store.find_run(run_id)?),
    }
}

fn parse_params(raw: Option<String>) -> Result<Map<String, Value>, CliError> {
    let Some(raw) = raw else {
        return Ok(Map::new());
    };
    serde_json::from_str::<Value>(&raw)
        .map_err(|error| CliError::usage(format!("--params must be a JSON object: {error}")))?
        .as_object()
        .cloned()
        .ok_or_else(|| CliError::usage("--params must be a JSON object"))
}

fn format_hardware_summary(probe: &MachineProbe) -> String {
    let mut parts = Vec::new();
    if let Some(first) = probe.gpus.first() {
        let mem_gb = (first.mem_total_mb as f64 / 1024.0).round() as u64;
        parts.push(format!("{}x {} {}GB", probe.gpus.len(), first.name, mem_gb));
    }
    if let Some(cpus) = probe.cpus {
        parts.push(format!("{cpus}C"));
    }
    if let Some(mem_mb) = probe.mem_total_mb {
        parts.push(format!("{}G RAM", (mem_mb as f64 / 1024.0).round() as u64));
    }
    parts.join(" · ")
}
