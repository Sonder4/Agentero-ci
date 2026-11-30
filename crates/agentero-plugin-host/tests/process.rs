use agentero_plugin_host::{
    is_plugin_worker_arg, manifest, read_line, run, Invocation, MAX_INVOCATION, WORKER_ARG,
};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_util::sync::CancellationToken;

fn executable() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_agentero-plugin-host"))
}
fn invocation(source: &str) -> Invocation {
    Invocation {
        source: source.into(),
        modules: Default::default(),
        entrypoint: None,
        command: "inspect".into(),
        context: json!({"paperRef":"papers/demo"}),
    }
}

fn failure_code(err: &str) -> &str {
    err.split_once(": ").map(|(code, _)| code).unwrap_or(err)
}

#[tokio::test]
async fn v2_imports_are_limited_to_the_snapshotted_package() {
    let mut input = invocation(
        "import { answer } from '../shared.js'; export function run() { return String(answer); }",
    );
    input.context = json!({"apiVersion":2});
    input.entrypoint = Some("dist/main.js".into());
    input
        .modules
        .insert("shared.js".into(), "export const answer = 42;".into());
    let result = run(
        executable(),
        input.clone(),
        CancellationToken::new(),
        |_| async { unreachable!() },
    )
    .await
    .unwrap();
    assert_eq!(result.value, "42");
    for name in [
        "../../outside.js",
        "os",
        "https://example.com/a.js",
        "/root.js",
    ] {
        input.source = format!(
            "import '{}' ; export function run() {{ return 'bad'; }}",
            name
        );
        assert!(
            run(
                executable(),
                input.clone(),
                CancellationToken::new(),
                |_| async { unreachable!() }
            )
            .await
            .is_err(),
            "{name}"
        );
    }
}

#[tokio::test]
async fn headless_cli_invokes_export_and_returns_json_via_real_worker() {
    let input = Invocation {
        source: r#"export const cli = { async daily(args, ctx) {
            const response = await agentero.net.fetch("https://huggingface.co/api/daily_papers");
            return { limit: args.limit, vault: ctx.vaultId, items: await response.json() };
        }};"#
            .into(),
        modules: Default::default(),
        entrypoint: None,
        command: "daily".into(),
        context: json!({"kind":"cli","args":{"limit":2},"ctx":{"vaultId":"vault-a"}}),
    };
    let result = run(
        executable(),
        input,
        CancellationToken::new(),
        |request| async move {
            assert_eq!(request.op, "net.fetch");
            assert_eq!(
                request.args["url"],
                "https://huggingface.co/api/daily_papers"
            );
            Ok(json!({"status":200,"url":request.args["url"],"body":"[1,2]"}))
        },
    )
    .await
    .unwrap();
    assert_eq!(
        result.value,
        json!({"limit":2,"vault":"vault-a","items":[1,2]})
    );
}

/// The bundled Drive plugin must load through the same manifest reader the
/// installer uses, including its `network.secrets` OAuth declaration.
#[test]
fn google_drive_bundle_manifest_is_installable() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/plugins/google-drive");
    let plugin = manifest::load(&root).expect("google-drive manifest");
    assert_eq!(plugin.manifest.id, "google-drive");
    assert_eq!(plugin.manifest.api_version, 2);
    let secret = &plugin.manifest.network.as_ref().unwrap().secrets[0];
    assert_eq!(secret.key, "drive");
    assert_eq!(secret.source, "oauth");
    let oauth = secret.oauth.as_ref().unwrap();
    assert!(oauth.pkce);
    // Same grant as the core Drive client, so one consent serves both.
    assert_eq!(
        oauth.scopes,
        vec![
            "openid",
            "https://www.googleapis.com/auth/userinfo.email",
            "https://www.googleapis.com/auth/drive.readonly",
            "https://www.googleapis.com/auth/drive.file",
        ]
    );
    // The built-in client is injected by the host; the manifest carries none.
    assert!(oauth.client_id.is_none());
    assert!(oauth.client_secret.is_none());
    assert!(plugin
        .manifest
        .permissions
        .iter()
        .any(|p| p == "agent:tools"));
    // The plugin declares the Drive API host and nothing broader.
    assert_eq!(
        plugin.manifest.network.as_ref().unwrap().hosts,
        vec!["www.googleapis.com"]
    );
    let namespace = plugin.manifest.cli.as_ref().unwrap();
    assert_eq!(namespace.namespace, "gdrive");
    let ids: Vec<_> = namespace.commands.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, vec!["accounts", "list", "download"]);
}

#[tokio::test]
async fn google_drive_lists_files_and_marks_folders() {
    let input = Invocation {
        source: include_str!("../../../resources/plugins/google-drive/main.js").into(),
        modules: Default::default(),
        entrypoint: Some("main.js".into()),
        command: "list".into(),
        context: json!({"kind":"cli","args":{"folder":"root-1","search":"thesis"},"ctx":{}}),
    };
    let result = run(
        executable(),
        input,
        CancellationToken::new(),
        |request| async move {
            assert_eq!(request.op, "net.fetch");
            // Folder scope and name search are combined so a search stays inside it.
            let url = request.args["url"].as_str().unwrap().to_string();
            assert!(
                url.contains("in%20parents"),
                "folder scope missing from {url}"
            );
            assert_eq!(request.args["secret"], "drive");
            Ok(json!({"status":200,"url":"u","body":serde_json::json!({
            "files":[
                {"id":"f1","name":"Papers","mimeType":"application/vnd.google-apps.folder"},
                {"id":"f2","name":"thesis.pdf","mimeType":"application/pdf","size":"2048"}
            ]
        }).to_string()}))
        },
    )
    .await
    .unwrap();
    assert_eq!(
        result.value["files"],
        json!([
            {"id":"f1","name":"Papers","mimeType":"application/vnd.google-apps.folder",
             "isFolder":true,"size":null,"modifiedTime":null,"webViewLink":null},
            {"id":"f2","name":"thesis.pdf","mimeType":"application/pdf",
             "isFolder":false,"size":2048,"modifiedTime":null,"webViewLink":null}
        ])
    );
    assert!(result.value["nextPageToken"].is_null());
}

#[tokio::test]
async fn google_drive_accounts_reports_metadata_only() {
    let input = Invocation {
        source: include_str!("../../../resources/plugins/google-drive/main.js").into(),
        modules: Default::default(),
        entrypoint: Some("main.js".into()),
        command: "accounts".into(),
        context: json!({"kind":"cli","args":{},"ctx":{}}),
    };
    let result = run(executable(), input, CancellationToken::new(), |request| async move {
        assert_eq!(request.op, "oauth.accounts");
        assert_eq!(request.args, json!({"key":"drive"}));
        Ok(json!({"key":"drive","defaultAccountId":"a1","accounts":[
            {"id":"a1","label":"me@example.com","status":"connected","scopeStale":false,"isDefault":true},
            {"id":"a2","label":"old@example.com","status":"expired","scopeStale":true,"isDefault":false}
        ]}))
    })
    .await
    .unwrap();
    assert_eq!(
        result.value,
        json!({"accounts":[
            {"id":"a1","label":"me@example.com","status":"connected","scopeStale":false,"isDefault":true},
            {"id":"a2","label":"old@example.com","status":"expired","scopeStale":true,"isDefault":false}
        ]})
    );
}

/// A named account travels with the secret key so the host picks its token.
#[tokio::test]
async fn google_drive_forwards_the_chosen_account() {
    for (command, args, op) in [
        ("list", json!({"account":"a2"}), "net.fetch"),
        (
            "download",
            json!({"file":"abc","path":"papers/x.pdf","account":"a2"}),
            "net.download",
        ),
    ] {
        let input = Invocation {
            source: include_str!("../../../resources/plugins/google-drive/main.js").into(),
            modules: Default::default(),
            entrypoint: Some("main.js".into()),
            command: command.into(),
            context: json!({"kind":"cli","args":args,"ctx":{}}),
        };
        run(
            executable(),
            input,
            CancellationToken::new(),
            move |request| async move {
                assert_eq!(request.op, op);
                assert_eq!(request.args["secret"], "drive");
                assert_eq!(request.args["account"], "a2");
                Ok(if op == "net.fetch" {
                    json!({"status":200,"url":"u","body":"{\"files\":[]}"})
                } else {
                    json!({"path":"papers/x.pdf","bytes":1,"sha256":"ab","url":"u"})
                })
            },
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn google_drive_download_returns_only_the_reference() {
    let input = Invocation {
        source: include_str!("../../../resources/plugins/google-drive/main.js").into(),
        modules: Default::default(),
        entrypoint: Some("main.js".into()),
        command: "download".into(),
        context: json!({"kind":"cli","args":{"file":"abc","path":"papers/demo/paper.pdf"},"ctx":{}}),
    };
    let result = run(
        executable(),
        input,
        CancellationToken::new(),
        |request| async move {
            assert_eq!(request.op, "net.download");
            assert!(request.args["url"]
                .as_str()
                .unwrap()
                .ends_with("/files/abc?alt=media"));
            assert_eq!(request.args["path"], "papers/demo/paper.pdf");
            assert_eq!(request.args["secret"], "drive");
            Ok(json!({"path":"papers/demo/paper.pdf","bytes":2048,"sha256":"ab","url":"u"}))
        },
    )
    .await
    .unwrap();
    // The plugin must not echo any content back, only the host's reference.
    assert_eq!(
        result.value,
        json!({"path":"papers/demo/paper.pdf","bytes":2048,"sha256":"ab"})
    );
}

#[tokio::test]
async fn hf_daily_example_formats_results_and_reports_provider_errors() {
    let input = Invocation {
        source: include_str!("../../../resources/plugins/hf-daily/main.js").into(),
        modules: Default::default(),
        entrypoint: Some("main.js".into()),
        command: "daily".into(),
        context: json!({"kind":"cli","args":{"date":"2026-11-26","limit":2},"ctx":{}}),
    };
    let result = run(executable(), input.clone(), CancellationToken::new(), |request| async move {
        assert_eq!(request.op, "net.fetch");
        assert_eq!(request.args["url"], "https://huggingface.co/api/daily_papers?limit=2&date=2026-11-26");
        Ok(json!({"status":200,"url":request.args["url"],"body":"[{\"title\":\"Example\",\"paper\":{\"id\":\"p1\",\"upvotes\":3}}]"}))
    }).await.unwrap();
    assert_eq!(
        result.value,
        json!({"items":[{"id":"p1","title":"Example","upvotes":3}]})
    );

    let error = run(executable(), input, CancellationToken::new(), |_| async {
        Ok(json!({"status":500,"url":"https://huggingface.co/","body":""}))
    })
    .await
    .unwrap_err();
    assert_eq!(failure_code(&error), "plugin_exception");
}

#[tokio::test]
async fn command_crosses_real_process_boundary_and_uses_broker() {
    let result = run(
        executable(),
        invocation(
            r#"
        export async function run(command, context) {
            const paper = await agentero.call("paper.get", {ref: context.paperRef});
            return `${command}: ${paper.title}`;
        }
    "#,
        ),
        CancellationToken::new(),
        |request| async move {
            assert_eq!(request.op, "paper.get");
            assert_eq!(request.args, json!({"ref":"papers/demo"}));
            Ok(json!({"title":"Demo"}))
        },
    )
    .await
    .unwrap();
    assert_eq!(result.value, "inspect: Demo");
}

#[tokio::test]
async fn guest_has_no_ambient_io_and_broker_denial_reaches_guest() {
    let result = run(executable(), invocation(r#"
        export async function run() {
            if ([typeof process, typeof require, typeof fetch, typeof document, typeof std, typeof os].some(x => x !== "undefined")) throw Error("ambient IO");
            try { await agentero.call("file.write", {}); }
            catch (e) { return e.message; }
            throw Error("permission bypass");
        }
    "#), CancellationToken::new(), |_| async { Err("plugin_operation_denied".into()) }).await.unwrap();
    assert_eq!(result.value, "plugin_operation_denied");
}

#[tokio::test]
async fn cancellation_terminates_a_looping_child_and_next_run_works() {
    let token = CancellationToken::new();
    let cancel = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let result = run(
        executable(),
        invocation("export function run() { while (true) {} }"),
        token,
        |_| async { Ok(json!(null)) },
    )
    .await;
    assert_eq!(result.unwrap_err(), "plugin_cancelled");
    let next = run(
        executable(),
        invocation("export function run() { return 'ok'; }"),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await
    .unwrap();
    assert_eq!(next.value, "ok");
}

#[tokio::test]
async fn runaway_code_and_memory_exhaustion_fail_within_deadline() {
    for source in [
        "export function run() { while (true) {} }",
        "export function run() { const a = []; while (true) a.push(new Array(100000).fill(1)); }",
        "import * as os from 'os'; export function run() { return os; }",
        "export function run() { throw Error('plugin crashed'); }",
    ] {
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            run(
                executable(),
                invocation(source),
                CancellationToken::new(),
                |_| async { Ok(json!(null)) },
            ),
        )
        .await
        .expect("supervisor must terminate child");
        let err = result.expect_err("runaway must fail");
        if source == "export function run() { while (true) {} }" {
            let code = failure_code(&err);
            assert!(
                code == "plugin_timeout" || code == "plugin_exception",
                "{err}"
            );
        }
    }
}

#[tokio::test]
async fn oversized_output_cannot_escape_frame_limit() {
    let result = run(
        executable(),
        invocation("export function run() { return 'x'.repeat(300000); }"),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await;
    assert_eq!(failure_code(&result.unwrap_err()), "plugin_frame_too_large");
}

#[tokio::test]
async fn overlong_string_result_is_invalid() {
    let result = run(
        executable(),
        invocation("export function run() { return 'x'.repeat(5000); }"),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await;
    assert_eq!(failure_code(&result.unwrap_err()), "plugin_invalid_result");
}

#[tokio::test]
async fn guest_throw_cannot_impersonate_permission_denied() {
    let err = run(
        executable(),
        invocation(r#"export function run() { throw "plugin_permission_denied"; }"#),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await
    .unwrap_err();
    assert_eq!(failure_code(&err), "plugin_exception");
    assert_ne!(err, "plugin_permission_denied");
}

#[tokio::test]
async fn call_limit_counts_only_broker_calls() {
    let calls = AtomicUsize::new(0);
    let ok = run(
        executable(),
        invocation(
            r#"
            export async function run() {
                for (let i = 0; i < 64; i++) await agentero.call("ping", {});
                return "done";
            }
            "#,
        ),
        CancellationToken::new(),
        |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(json!(null)) }
        },
    )
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 64);
    assert_eq!(ok.value, "done");

    let calls = AtomicUsize::new(0);
    let err = run(
        executable(),
        invocation(
            r#"
            export async function run() {
                for (let i = 0; i < 65; i++) await agentero.call("ping", {});
                return "done";
            }
            "#,
        ),
        CancellationToken::new(),
        |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok(json!(null)) }
        },
    )
    .await
    .unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 64);
    assert_eq!(failure_code(&err), "plugin_call_limit");
}

#[tokio::test]
async fn ready_clean_env_is_true_when_parent_clears_env() {
    let output = run(
        executable(),
        invocation("export function run() { return 'ok'; }"),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await
    .unwrap();
    assert!(output.clean_env);
    assert_eq!(output.value, "ok");
}

#[tokio::test]
async fn quoted_source_within_invocation_budget_runs() {
    let mut source = String::from("export function run() { return \"ok\"; }\n/*");
    source.push_str(&"\"".repeat(100 * 1024));
    source.push_str("*/");
    assert!(source.len() <= 128 * 1024);
    let output = run(
        executable(),
        invocation(&source),
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await
    .unwrap();
    assert_eq!(output.value, "ok");
}

#[tokio::test]
async fn oversized_invocation_is_rejected_without_spawn() {
    let mut input = invocation("export function run() { return 'no'; }");
    input.source = "a".repeat(MAX_INVOCATION);
    let err = run(
        Path::new("missing-plugin-worker"),
        input,
        CancellationToken::new(),
        |_| async { Ok(json!(null)) },
    )
    .await
    .unwrap_err();
    assert_eq!(failure_code(&err), "plugin_frame_too_large");
}

#[tokio::test]
async fn lifecycle_and_event_exports_receive_their_snapshot() {
    let mut input = invocation(
        r#"
        export function activate(context) { return context.settings.label; }
        export function onEvent(event, context) { return `${event}:${context.payload.paperId}`; }
        export function deactivate() { return "released"; }
    "#,
    );
    for (kind, expected) in [
        ("activate", "ready"),
        ("event", "paper:opened:demo"),
        ("deactivate", "released"),
    ] {
        input.context = json!({"kind":kind,"event":"paper:opened","payload":{"paperId":"demo"},"settings":{"label":"ready"}});
        let result = run(
            executable(),
            input.clone(),
            CancellationToken::new(),
            |_| async { Err("unexpected call".into()) },
        )
        .await
        .unwrap();
        assert_eq!(result.value, expected);
    }
}

#[test]
fn read_line_returns_both_frames_from_one_buffer() {
    let mut input = std::io::Cursor::new(
        "{\"type\":\"ready\",\"cleanEnv\":true}\n{\"type\":\"done\",\"value\":null}\n",
    );
    let first = read_line(&mut input).unwrap();
    let second = read_line(&mut input).unwrap();
    assert_eq!(first, "{\"type\":\"ready\",\"cleanEnv\":true}\n");
    assert_eq!(second, "{\"type\":\"done\",\"value\":null}\n");
}

#[test]
fn plugin_worker_arg_matches_only_the_exact_flag() {
    assert!(is_plugin_worker_arg(Some(WORKER_ARG)));
    assert!(!is_plugin_worker_arg(None));
    assert!(!is_plugin_worker_arg(Some(
        "--agentero-plugin-worker-extra"
    )));
    assert!(!is_plugin_worker_arg(Some("agentero-plugin-worker")));
}
