use super::{fail, finished_payload, resolve, Relativizer};
use crate::core::error::AppError;
use crate::features::compile::types::{artifacts, LatexArtifacts, LatexBuildOptions};
use crate::features::jobs::{JobCenter, JobKind, JobState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs, io, path::Path};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BuildOptions {
    out_dir: Option<String>,
    aux_dir: Option<String>,
    jobname: Option<String>,
    #[serde(default)]
    force: bool,
}

fn invalid_build() -> AppError {
    fail(
        "writing_invalid_params",
        "Use project-relative output directories and a single jobname",
    )
}

pub(super) fn options(
    root: &Path,
    source: &Path,
    raw: BuildOptions,
) -> Result<LatexBuildOptions, AppError> {
    let parent = source.parent().ok_or_else(invalid_build)?;
    let rel = Relativizer::new(root)
        .path(&parent.to_string_lossy())
        .ok_or_else(invalid_build)?;
    let directory = |value: Option<String>| -> Result<Option<String>, AppError> {
        let Some(value) = value else {
            return Ok(None);
        };
        let value = value.replace('\\', "/");
        if value.split('/').any(|part| !plain_component(part)) {
            return Err(invalid_build());
        }
        let dir = format!("{rel}/{value}");
        let path = scoped(root, &dir)?;
        if path.try_exists()? && !path.is_dir() {
            return Err(invalid_build());
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    };
    if raw
        .jobname
        .as_deref()
        .is_some_and(|name| !plain_component(name))
    {
        return Err(invalid_build());
    }
    let options = LatexBuildOptions {
        out_dir: directory(raw.out_dir)?,
        aux_dir: directory(raw.aux_dir)?,
        jobname: raw.jobname,
        force: raw.force,
        ..Default::default()
    };
    let output =
        artifacts(source, &options).map_err(|message| fail("writing_invalid_params", message))?;
    validate_artifacts(root, &output)?;
    Ok(options)
}

fn plain_component(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('.')
        && !value.ends_with(['.', ' '])
        && !value.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*', '%'])
        && !value.chars().any(char::is_control)
}

fn scoped(root: &Path, rel: &str) -> Result<std::path::PathBuf, AppError> {
    if !rel.starts_with("thesis/") || rel.split('/').any(|part| !plain_component(part)) {
        return Err(invalid_build());
    }
    let mut candidate = root.canonicalize()?;
    for part in rel.split('/') {
        candidate.push(part);
        match candidate.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() || candidate.canonicalize()? != candidate => {
                return Err(invalid_build());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(candidate)
}

fn artifact_paths(
    root: &Path,
    output: &LatexArtifacts,
) -> Result<Vec<(std::path::PathBuf, String)>, AppError> {
    let rel = Relativizer::new(root);
    let name = Path::new(&output.pdf_path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(invalid_build)?;
    let mut paths = Vec::new();
    for dir in [&output.out_dir, &output.aux_dir] {
        for suffix in [
            "aux",
            "log",
            "agentero.log",
            "fls",
            "fdb_latexmk",
            "synctex.gz",
            "synctex",
            "xdv",
            "toc",
            "out",
            "lof",
            "lot",
            "bbl",
            "blg",
            "bcf",
            "run.xml",
            "nav",
            "snm",
            "vrb",
            "ilg",
            "ind",
        ] {
            let path = Path::new(dir).join(format!("{name}.{suffix}"));
            let relative = rel
                .path(&path.to_string_lossy())
                .ok_or_else(invalid_build)?;
            if !paths.iter().any(|(_, item)| item == &relative) {
                paths.push((scoped(root, &relative)?, relative));
            }
        }
    }
    Ok(paths)
}

fn validate_artifacts(root: &Path, output: &LatexArtifacts) -> Result<(), AppError> {
    let rel = Relativizer::new(root);
    for path in [&output.pdf_path, &output.synctex_path] {
        let path = scoped(root, &rel.path(path).ok_or_else(invalid_build)?)?;
        if path.try_exists()? && !path.is_file() {
            return Err(invalid_build());
        }
    }
    for (path, _) in artifact_paths(root, output)? {
        if path.try_exists()? && !path.is_file() {
            return Err(invalid_build());
        }
    }
    Ok(())
}

pub(crate) async fn status(center: &JobCenter, root: &Path, id: &str) -> Result<Value, AppError> {
    let missing = || {
        fail(
            "writing_not_found",
            "Compile job not found in the shared Vault",
        )
    };
    let job = center.snapshot(id).await.ok_or_else(missing)?;
    if job.kind != JobKind::LatexCompile || Path::new(&job.vault_path) != root.canonicalize()? {
        return Err(missing());
    }
    let rel = Relativizer::new(root);
    let tex_path = job.paper_path.as_deref().and_then(|path| {
        rel.path(path).or_else(|| {
            (!Path::new(path).is_absolute())
                .then(|| super::join_relative(Path::new(path)))
                .flatten()
        })
    });
    let result = job
        .params
        .as_ref()
        .and_then(|params| params.get("compileResult"))
        .filter(|_| !matches!(job.state, JobState::Queued | JobState::Running))
        .map(|payload| finished_payload(root, &rel, id, payload));
    Ok(
        json!({"jobId": id, "texPath": tex_path, "state": job.state, "progress": job.progress, "result": result}),
    )
}

pub(crate) async fn clean(
    center: &JobCenter,
    root: &Path,
    tex: &str,
    raw: BuildOptions,
) -> Result<Vec<String>, AppError> {
    let (source, rel) = resolve(root, tex, false)?;
    if !source.is_file() || !rel.to_ascii_lowercase().ends_with(".tex") {
        return Err(invalid_build());
    }
    let canonical_source = crate::core::fs::canonicalize_best_effort(&source);
    let active = center.list(Some(root), None).await.into_iter().any(|job| {
        job.kind == JobKind::LatexCompile
            && matches!(job.state, JobState::Queued | JobState::Running)
            && job.paper_path.is_some_and(|path| {
                let path = Path::new(&path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                };
                crate::core::fs::canonicalize_best_effort(&path) == canonical_source
            })
    });
    if active {
        return Err(fail(
            "writing_compile_active",
            "Wait for the active compile before cleaning",
        ));
    }
    clean_artifacts(root, &source, raw)
}

fn clean_artifacts(root: &Path, source: &Path, raw: BuildOptions) -> Result<Vec<String>, AppError> {
    let options = options(root, source, raw)?;
    let output =
        artifacts(source, &options).map_err(|message| fail("writing_invalid_params", message))?;
    let mut removed = Vec::new();
    for (path, relative) in artifact_paths(root, &output)? {
        match fs::remove_file(path) {
            Ok(()) => removed.push(relative),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::jobs::JobLane;

    #[tokio::test]
    async fn compile_status_is_scoped_to_paired_vault() {
        let vault = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let center = JobCenter::new();
        let job = center
            .enqueue_latex_compile(
                vault.path(),
                "thesis/main.tex",
                JobLane::Normal,
                false,
                None,
            )
            .await;
        let value = status(&center, vault.path(), &job.id).await.unwrap();
        assert_eq!(value["state"], "queued");
        assert_eq!(value["texPath"], "thesis/main.tex");
        assert!(status(&center, outside.path(), &job.id).await.is_err());
        assert!(status(&center, vault.path(), "unknown").await.is_err());
    }

    #[tokio::test]
    async fn clean_refuses_to_remove_outputs_during_a_compile() {
        let vault = tempfile::tempdir().unwrap();
        let root = vault.path();
        let project = root.join("thesis/project");
        fs::create_dir_all(&project).unwrap();
        let source = project.join("main.tex");
        fs::write(&source, "source").unwrap();
        fs::write(project.join("main.aux"), "intermediate").unwrap();
        let center = JobCenter::new();
        center
            .enqueue_latex_compile(
                root,
                source.to_string_lossy().into_owned(),
                crate::features::jobs::JobLane::Normal,
                false,
                None,
            )
            .await;
        assert!(clean(
            &center,
            root,
            "thesis/project/main.tex",
            BuildOptions::default()
        )
        .await
        .is_err());
        assert!(project.join("main.aux").is_file());
    }
    #[test]
    fn custom_outputs_stay_below_project_and_clean_keeps_source_and_pdf() {
        let vault = tempfile::tempdir().unwrap();
        let project = vault.path().join("thesis/project");
        fs::create_dir_all(project.join("output")).unwrap();
        let source = project.join("main.tex");
        fs::write(&source, "a source").unwrap();
        fs::write(project.join("output/custom.aux"), "an intermediate").unwrap();
        fs::write(project.join("output/custom.pdf"), "a PDF").unwrap();
        fs::write(project.join("output/other.aux"), "another project").unwrap();
        let build = |dir: &str| BuildOptions {
            out_dir: Some(dir.into()),
            jobname: Some("custom".into()),
            ..Default::default()
        };
        assert!(options(vault.path(), &source, build("../outside")).is_err());
        assert!(options(vault.path(), &source, build("C:/outside")).is_err());
        assert!(serde_json::from_value::<BuildOptions>(json!({"recipe":{"tools":[]}})).is_err());
        let removed = clean_artifacts(vault.path(), &source, build("output")).unwrap();
        assert_eq!(removed, ["thesis/project/output/custom.aux"]);
        assert!(source.is_file());
        assert!(project.join("output/custom.pdf").is_file());
        assert!(project.join("output/other.aux").is_file());
    }
}
