use super::*;
use serde_json::json;

const MAIN: &str = "thesis/paper/main.tex";

fn vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("thesis/paper/sec")).unwrap();
    fs::create_dir_all(dir.path().join("papers/a")).unwrap();
    fs::write(dir.path().join(MAIN), "hello").unwrap();
    fs::write(dir.path().join("papers/a/notes.tex"), "outside the shelf").unwrap();
    dir
}

fn op() -> Option<String> {
    Some(uuid::Uuid::new_v4().to_string())
}

fn write(
    vault: &Path,
    path: &str,
    content: &str,
    base: Option<String>,
    operation: Option<String>,
) -> Result<WriteOutcome, AppError> {
    write_if_version(
        vault,
        WriteArgs {
            path: path.to_string(),
            content: content.to_string(),
            base_sha256: base,
            operation_id: operation,
        },
    )
}

fn disk(vault: &Path, rel: &str) -> String {
    fs::read_to_string(vault.join(rel)).unwrap()
}

#[test]
fn matching_base_writes_and_returns_the_new_sha() {
    let v = vault();
    let before = read_text(v.path(), MAIN).unwrap();
    assert_eq!(before.path, MAIN);
    assert_eq!(before.sha256, sha256_hex(b"hello"));

    let outcome = write(v.path(), MAIN, "world", Some(before.sha256), op()).unwrap();
    let WriteOutcome::Written {
        path, sha256, size, ..
    } = outcome
    else {
        panic!("expected a write, got {outcome:?}");
    };
    assert_eq!(path, MAIN);
    assert_eq!(sha256, sha256_hex(b"world"));
    assert_eq!(size, 5);
    assert_eq!(disk(v.path(), MAIN), "world");
    assert_eq!(read_text(v.path(), MAIN).unwrap().sha256, sha256);
}

#[test]
fn stale_base_returns_a_conflict_and_leaves_the_disk_alone() {
    let v = vault();
    let base = read_text(v.path(), MAIN).unwrap().sha256;
    // The desktop editor saves in between.
    fs::write(v.path().join(MAIN), "desktop edit").unwrap();

    let outcome = write(v.path(), MAIN, "tablet edit", Some(base), op()).unwrap();
    assert_eq!(
        outcome,
        WriteOutcome::Conflict {
            path: MAIN.to_string(),
            current_sha256: Some(sha256_hex(b"desktop edit")),
            current_content: Some("desktop edit".to_string()),
        }
    );
    assert_eq!(disk(v.path(), MAIN), "desktop edit");
}

#[test]
fn missing_base_only_creates_new_files() {
    let v = vault();
    let existing = write(v.path(), MAIN, "clobber", None, op()).unwrap();
    assert!(matches!(existing, WriteOutcome::Conflict { .. }));
    assert_eq!(disk(v.path(), MAIN), "hello");

    let created = write(v.path(), "thesis/paper/sec/new.tex", "new", None, op()).unwrap();
    assert!(matches!(created, WriteOutcome::Written { .. }));
    assert_eq!(disk(v.path(), "thesis/paper/sec/new.tex"), "new");

    // A base for a file that does not exist is a conflict, not a create.
    let ghost = write(
        v.path(),
        "thesis/paper/ghost.tex",
        "x",
        Some(sha256_hex(b"x")),
        op(),
    )
    .unwrap();
    assert_eq!(
        ghost,
        WriteOutcome::Conflict {
            path: "thesis/paper/ghost.tex".to_string(),
            current_sha256: None,
            current_content: None,
        }
    );
    assert!(!v.path().join("thesis/paper/ghost.tex").exists());
}

#[test]
fn writes_are_atomic_and_leave_no_staging_file() {
    let v = vault();
    let base = read_text(v.path(), MAIN).unwrap().sha256;
    let body = "x".repeat(512 * 1024);
    write(v.path(), MAIN, &body, Some(base), op()).unwrap();
    assert_eq!(disk(v.path(), MAIN), body);

    let leftovers: Vec<_> = fs::read_dir(v.path().join("thesis/paper"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp") || name.contains("agentero-rename"))
        .collect();
    assert!(leftovers.is_empty(), "staging files left: {leftovers:?}");

    // The staging name carries the watcher's content-replace marker.
    let staged = temp_name(&v.path().join(MAIN));
    assert!(staged.starts_with(".main.tex.agentero-rename-"));
    assert!(staged.ends_with(".tmp"));
}

#[test]
fn unchanged_content_does_not_touch_the_file() {
    let v = vault();
    let file = v.path().join(MAIN);
    let before = fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let base = sha256_hex(b"hello");
    let outcome = write(v.path(), MAIN, "hello", Some(base.clone()), op()).unwrap();
    assert!(matches!(outcome, WriteOutcome::Written { ref sha256, .. } if *sha256 == base));
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
}

#[test]
fn retried_operation_gets_the_first_answer() {
    let v = vault();
    let base = sha256_hex(b"hello");
    let id = op();
    let first = write(v.path(), MAIN, "once", Some(base.clone()), id.clone()).unwrap();
    // Same request again after a path switch: the base is now stale on disk.
    let retry = write(v.path(), MAIN, "once", Some(base.clone()), id).unwrap();
    assert_eq!(first, retry);
    // A new operation with the stale base is a real conflict.
    let other = write(v.path(), MAIN, "twice", Some(base), op()).unwrap();
    assert!(matches!(other, WriteOutcome::Conflict { .. }));
    assert_eq!(disk(v.path(), MAIN), "once");
}

#[test]
fn rejects_paths_that_leave_the_writing_shelf() {
    let v = vault();
    let absolute = v.path().join(MAIN).to_string_lossy().into_owned();
    let cases = [
        "../outside.tex",
        "thesis/../papers/a/notes.tex",
        "thesis/paper/../../papers/a/notes.tex",
        "papers/a/notes.tex",
        "/etc/passwd",
        "C:/Windows/win.ini",
        "C:\\Windows\\win.ini",
        "\\\\server\\share\\x.tex",
        "",
        absolute.as_str(),
    ];
    for path in cases {
        let read = read_text(v.path(), path).unwrap_err();
        assert_eq!(read.code(), "writing_path_invalid", "read {path:?}");
        let wrote = write(v.path(), path, "x", None, op()).unwrap_err();
        assert_eq!(wrote.code(), "writing_path_invalid", "write {path:?}");
        assert_eq!(
            pdf_info(v.path(), path).unwrap_err().code(),
            "writing_path_invalid",
            "pdf {path:?}"
        );
    }
    assert_eq!(disk(v.path(), "papers/a/notes.tex"), "outside the shelf");
    assert_eq!(
        list_tree(v.path(), "papers", None).unwrap_err().code(),
        "writing_path_invalid"
    );
}

#[cfg(unix)]
#[test]
fn rejects_links_out_of_the_shelf() {
    let v = vault();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.tex"), "secret").unwrap();
    std::os::unix::fs::symlink(outside.path(), v.path().join("thesis/paper/link")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret.tex"),
        v.path().join("thesis/paper/secret.tex"),
    )
    .unwrap();
    for path in ["thesis/paper/link/secret.tex", "thesis/paper/secret.tex"] {
        assert_eq!(
            read_text(v.path(), path).unwrap_err().code(),
            "writing_path_invalid"
        );
        assert_eq!(
            write(v.path(), path, "x", Some(sha256_hex(b"secret")), op())
                .unwrap_err()
                .code(),
            "writing_path_invalid"
        );
    }
    assert_eq!(
        fs::read_to_string(outside.path().join("secret.tex")).unwrap(),
        "secret"
    );
    let tree = list_tree(v.path(), "thesis/paper", None).unwrap();
    assert!(tree
        .entries
        .iter()
        .all(|entry| !entry.path.contains("link")));
}

#[test]
fn tree_lists_relative_paths_without_build_output() {
    let v = vault();
    let paper = v.path().join("thesis/paper");
    fs::write(paper.join("sec/intro.tex"), "intro").unwrap();
    fs::write(paper.join("refs.bib"), "@misc{a}").unwrap();
    fs::write(paper.join("main.aux"), "").unwrap();
    fs::write(paper.join("main.synctex.gz"), "").unwrap();
    fs::write(paper.join(".main.tex.agentero-rename-1.tmp"), "").unwrap();
    fs::create_dir_all(paper.join(".git")).unwrap();

    let tree = list_tree(v.path(), "thesis/paper", None).unwrap();
    let paths: Vec<_> = tree
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(tree.root_path, "thesis/paper");
    assert_eq!(
        paths,
        [
            "thesis/paper/main.tex",
            "thesis/paper/refs.bib",
            "thesis/paper/sec",
            "thesis/paper/sec/intro.tex",
        ]
    );
    assert!(!tree.truncated);

    let shallow = list_tree(v.path(), "thesis/paper", Some(1)).unwrap();
    assert!(shallow
        .entries
        .iter()
        .all(|entry| entry.path != "thesis/paper/sec/intro.tex"));
}

#[test]
fn projects_come_from_the_shelf_and_the_manifest() {
    let v = vault();
    let nested = v.path().join("thesis/nested/src");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("paper.tex"), "x").unwrap();
    fs::write(
        v.path().join("thesis/nested/agentero.project.json"),
        r#"{"schemaVersion":1,"mainFile":"src/paper.tex"}"#,
    )
    .unwrap();
    let projects = list_projects(v.path()).unwrap();
    let summary: Vec<_> = projects
        .iter()
        .map(|project| (project.path.as_str(), project.main_file.as_deref()))
        .collect();
    assert_eq!(
        summary,
        [
            ("thesis/nested", Some("thesis/nested/src/paper.tex")),
            ("thesis/paper", Some("thesis/paper/main.tex")),
        ]
    );
}

#[test]
fn compile_events_reach_only_the_device_that_enqueued() {
    let v = vault();
    let root = v.path();
    let outside = tempfile::tempdir().unwrap();
    let pdf = b"%PDF-1.7 fake";
    fs::write(root.join("thesis/paper/main.pdf"), pdf).unwrap();
    let abs = |rel: &str| root.join(rel).to_string_lossy().into_owned();

    let mut jobs = CompileSubscriptions::default();
    jobs.observe_rpc("writing_compile_enqueue", &Ok(json!({ "jobId": "job-1" })));
    jobs.observe_rpc("writing_compile_enqueue", &Err(AppError::message("busy")));
    jobs.observe_rpc("vault_read_text", &Ok(json!({ "jobId": "job-x" })));

    // The desktop's own compile and unrelated jobs stay on the Host.
    for job in ["job-2", "job-x"] {
        let event = json!({ "jobId": job, "rootPath": abs(MAIN), "line": "l" });
        assert!(jobs.forward(root, "compile:log", &event).is_none());
    }

    let log = jobs
        .forward(
            root,
            "compile:log",
            &json!({ "jobId": "job-1", "rootPath": abs(MAIN), "line": "This is XeTeX" }),
        )
        .unwrap();
    assert_eq!(
        log,
        json!({ "jobId": "job-1", "rootPath": MAIN, "line": "This is XeTeX" })
    );

    let finished = jobs
        .forward(
            root,
            "compile:finished",
            &json!({
                "jobId": "job-1",
                "rootPath": abs(MAIN),
                "success": true,
                "pdfPath": abs("thesis/paper/main.pdf"),
                "logPath": abs("thesis/paper/main.log"),
                "synctexPath": "",
                "dependencies": [
                    abs("thesis/paper/sec/intro.tex"),
                    outside.path().join("article.cls").to_string_lossy(),
                ],
                "diagnostics": [{
                    "path": abs(MAIN), "line": 3, "column": 1,
                    "severity": "error", "message": "Undefined control sequence.",
                    "source": "latex",
                }],
            }),
        )
        .unwrap();
    assert_eq!(finished["rootPath"], MAIN);
    assert_eq!(finished["pdfPath"], "thesis/paper/main.pdf");
    assert_eq!(finished["logPath"], "thesis/paper/main.log");
    assert_eq!(finished["synctexPath"], Value::Null);
    assert_eq!(
        finished["dependencies"],
        json!(["thesis/paper/sec/intro.tex"])
    );
    assert_eq!(finished["diagnostics"][0]["path"], MAIN);
    assert_eq!(finished["diagnostics"][0]["line"], 3);
    assert_eq!(finished["pdf"]["path"], "thesis/paper/main.pdf");
    assert_eq!(finished["pdf"]["size"], pdf.len());
    assert_eq!(finished["pdf"]["sha256"], sha256_hex(pdf));
    // No Host absolute path leaks into the payload.
    let text = finished.to_string();
    assert!(!text.contains(&*root.to_string_lossy().replace('\\', "\\\\")));
    assert!(!text.contains("article.cls"));

    // The subscription ends with the job.
    let late = json!({ "jobId": "job-1", "rootPath": abs(MAIN), "line": "late" });
    assert!(jobs.forward(root, "compile:log", &late).is_none());
}

#[test]
fn failed_compile_carries_no_pdf_version() {
    let v = vault();
    let root = v.path();
    fs::write(root.join("thesis/paper/main.pdf"), b"old").unwrap();
    let mut jobs = CompileSubscriptions::default();
    jobs.observe_rpc("writing_compile_enqueue", &Ok(json!({ "jobId": "job-9" })));
    let finished = jobs
        .forward(
            root,
            "compile:finished",
            &json!({
                "jobId": "job-9",
                "rootPath": root.join(MAIN).to_string_lossy(),
                "success": false,
                "pdfPath": root.join("thesis/paper/main.pdf").to_string_lossy(),
                "logPath": "", "synctexPath": "",
                "dependencies": [], "diagnostics": [],
            }),
        )
        .unwrap();
    assert_eq!(finished["success"], false);
    assert_eq!(finished["pdf"], Value::Null);
}

#[test]
fn pdf_info_matches_the_paper_pdf_shape() {
    let v = vault();
    let bytes = vec![7u8; 300 * 1024];
    fs::write(v.path().join("thesis/paper/main.pdf"), &bytes).unwrap();
    let info = pdf_info(v.path(), "thesis/paper/main.pdf").unwrap();
    assert_eq!(info.path, "thesis/paper/main.pdf");
    assert_eq!(info.size, bytes.len() as u64);
    assert_eq!(info.sha256, sha256_hex(&bytes));
    let value = serde_json::to_value(&info).unwrap();
    let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["modifiedAt", "path", "sha256", "size"]);
    assert_eq!(
        pdf_info(v.path(), MAIN).unwrap_err().code(),
        "writing_path_invalid"
    );
}
