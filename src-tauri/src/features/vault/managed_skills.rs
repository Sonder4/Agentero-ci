use crate::app::vault_session::VaultHolders;
use crate::core::blocking::run_blocking;
use crate::core::error::{ApiResult, AppError};
use crate::core::log_util::OpTimer;
use crate::features::agent::{managed_pi, AgentQueryPool, AgentWarmPool};
use agentero_core::features::managed_skills::{self, ManagedSkill, SkillConflict};
use agentero_core::features::paper::import::skill;
use agentero_core::features::paper::scholar_api::identifiers::extract_skill_source;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;

static WRITING_PROJECTS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum SkillLibraryAction {
    Create { name: String, description: String },
    Add { source: String },
    Enable { name: String },
    Disable { name: String },
    Edit { name: String, content: String },
    Delete { name: String },
    Open { name: String, builtin: bool },
}

#[tauri::command]
#[specta::specta]
pub async fn managed_skills_list() -> ApiResult<Vec<ManagedSkill>> {
    run_blocking(|| {
        OpTimer::start("managed_skills_list")
            .finish_result(managed_skills::list(&managed_skills::user_root()))
    })
    .await
}

fn local_path(path: &str) -> Result<PathBuf, AppError> {
    let path = PathBuf::from(path.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err(AppError::message("Enter an absolute local project folder"));
    }
    Ok(path)
}

#[tauri::command]
#[specta::specta]
pub async fn managed_skills_conflicts(path: String) -> ApiResult<Vec<SkillConflict>> {
    run_blocking(move || {
        OpTimer::start("managed_skills_conflicts")
            .finish_result(local_path(&path).and_then(|path| managed_skills::conflicts(&path)))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn managed_skills_replace(path: String, conflict: SkillConflict) -> ApiResult<String> {
    run_blocking(move || {
        OpTimer::start("managed_skills_replace").finish_result(local_path(&path).and_then(|path| {
            managed_skills::replace_local(&path, &managed_skills::user_root(), &conflict)
        }))
    })
    .await
}

async fn add_source(value: &str, users: &Path) -> Result<(), AppError> {
    let path = PathBuf::from(value.trim());
    if path.is_absolute() {
        let users = users.to_owned();
        return tokio::task::spawn_blocking(move || managed_skills::add_folder(&users, &path))
            .await
            .map_err(|err| AppError::message(err.to_string()))?;
    }
    let source = extract_skill_source(value)
        .ok_or_else(|| AppError::message("Enter an absolute folder path or a GitHub skill link"))?;
    let temp = tempfile::tempdir()?;
    let discovery = skill::discover_skill_source(temp.path(), &source, None, None).await?;
    let [candidate] = discovery.candidates.as_slice() else {
        skill::discard_skill_discovery(&discovery.discovery_id)?;
        return Err(AppError::message(
            "This repository contains multiple skills or no skills. Use a GitHub link to one skill folder",
        ));
    };
    let installed = skill::install_discovered_skills(
        temp.path(),
        &discovery.discovery_id,
        std::slice::from_ref(&candidate.name),
    )
    .await?;
    let Some(item) = installed.first() else {
        return Err(AppError::message("No skill was installed"));
    };
    let folder = temp.path().join(".agents/skills").join(&item.name);
    let users = users.to_owned();
    tokio::task::spawn_blocking(move || {
        let result = managed_skills::add_folder(&users, &folder);
        drop(temp);
        result
    })
    .await
    .map_err(|err| AppError::message(err.to_string()))?
}

fn open_skill(
    app: &tauri::AppHandle,
    users: &Path,
    name: &str,
    builtin: bool,
) -> Result<(), AppError> {
    if !managed_skills::list(users)?
        .iter()
        .any(|item| item.name == name && item.builtin == builtin)
    {
        return Err(AppError::message("Skill is missing"));
    }
    let path = if builtin {
        let resource = app
            .path()
            .resource_dir()
            .map_err(|err| AppError::message(err.to_string()))?;
        let path = resource.join("skills").join(name);
        if path.join("SKILL.md").is_file() {
            path
        } else {
            resource
                .join("_up_/templates/vault/.agents/skills")
                .join(name)
        }
    } else {
        users.join(name)
    };
    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|err| AppError::message(err.to_string()))
}

pub(crate) fn open_project_paths(app: &tauri::AppHandle) -> Vec<PathBuf> {
    let mut paths = app
        .state::<VaultHolders>()
        .vault_keys()
        .into_iter()
        .map(PathBuf::from)
        .collect::<BTreeSet<_>>();
    if let Ok(mut projects) = WRITING_PROJECTS.lock() {
        projects.retain(|path| path.is_dir());
        paths.extend(projects.iter().cloned());
    }
    paths
        .into_iter()
        .filter(|path| path.is_absolute() && path.is_dir())
        .collect()
}

fn sync_after_change(app: &tauri::AppHandle, users: &Path) -> Result<(), AppError> {
    let mut failure = None;
    for path in open_project_paths(app) {
        if let Err(error) = managed_skills::sync_project(&path, users) {
            log::warn!("managed skills sync {}: {error}", path.display());
            failure = Some(error);
        }
    }
    let pi_home = managed_pi::home();
    if pi_home.is_dir() {
        match managed_skills::sync_pi_home(&pi_home, users) {
            Ok(()) => {
                app.state::<Arc<AgentWarmPool>>()
                    .discard_agent(managed_pi::ID);
                app.state::<Arc<AgentQueryPool>>()
                    .discard_agent(managed_pi::ID);
            }
            Err(error) => {
                log::warn!("managed skills sync for built-in Pi: {error}");
                failure = Some(error);
            }
        }
    }
    match failure {
        Some(error) => Err(AppError::message(format!(
            "Skill saved, but project sync failed: {error}"
        ))),
        None => Ok(()),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn managed_skills_change(
    app: tauri::AppHandle,
    action: SkillLibraryAction,
) -> ApiResult<()> {
    let op = OpTimer::start("managed_skills_change");
    let users = managed_skills::user_root();
    if let SkillLibraryAction::Add { source } = action {
        if let Err(error) = add_source(&source, &users).await {
            return op.finish_result(Err(error));
        }
        return run_blocking(move || op.finish_result(sync_after_change(&app, &users))).await;
    }
    run_blocking(move || {
        let result = match action {
            SkillLibraryAction::Create { name, description } => {
                managed_skills::create(&users, &name, &description)
            }
            SkillLibraryAction::Enable { name } => {
                managed_skills::change(&users, &name, "enable", "")
            }
            SkillLibraryAction::Disable { name } => {
                managed_skills::change(&users, &name, "disable", "")
            }
            SkillLibraryAction::Edit { name, content } => {
                managed_skills::change(&users, &name, "edit", &content)
            }
            SkillLibraryAction::Delete { name } => {
                managed_skills::change(&users, &name, "delete", "")
            }
            SkillLibraryAction::Open { name, builtin } => {
                return op.finish_result(open_skill(&app, &users, &name, builtin));
            }
            SkillLibraryAction::Add { .. } => unreachable!("handled by async downloader"),
        };
        op.finish_result(result.and_then(|()| sync_after_change(&app, &users)))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn managed_skills_sync(
    app: tauri::AppHandle,
    path: String,
    writing_project: bool,
) -> ApiResult<()> {
    run_blocking(move || {
        let op = OpTimer::start("managed_skills_sync");
        let path = PathBuf::from(path.trim());
        if !path.is_absolute() || !path.is_dir() {
            return op.finish_result(Err(AppError::message(
                "Enter an absolute local project folder",
            )));
        }
        if writing_project {
            if let Ok(mut paths) = WRITING_PROJECTS.lock() {
                paths.insert(path.clone());
            }
        }
        op.finish_result(
            managed_skills::sync_project(&path, &managed_skills::user_root()).and_then(|_| {
                if writing_project {
                    crate::integration::mcp::managed::sync_project(&app, &path)?;
                }
                Ok(())
            }),
        )
    })
    .await
}
