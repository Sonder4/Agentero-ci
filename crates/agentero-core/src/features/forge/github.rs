//! Small GitHub REST provider; no third-party SDK or runtime dependency.

use super::transport::{self, Operation};
use super::{
    authorization, ForgeAccount, ForgeIssue, ForgeRepository, ForgeRepositoryPage,
    GitHostingProvider, NewIssue, RepositoryQuery,
};
use crate::error::AppError;
use reqwest::{
    header::{HeaderValue, ACCEPT, AUTHORIZATION},
    Method, RequestBuilder,
};
use serde::Deserialize;
use std::time::Duration;

const API: &str = "https://api.github.com";

pub struct GitHub {
    authorization: HeaderValue,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHub").finish_non_exhaustive()
    }
}

impl GitHub {
    pub fn new(token: &str) -> Result<Self, AppError> {
        Ok(Self {
            authorization: authorization(token)?,
        })
    }

    fn request(
        &self,
        method: Method,
        path: &str,
        operation: Operation,
    ) -> Result<RequestBuilder, AppError> {
        let client = match operation {
            Operation::Read => crate::http::shared_client()?,
            Operation::Create => transport::write_client()?,
        };
        Ok(client
            .request(method, format!("{API}{path}"))
            .header(AUTHORIZATION, self.authorization.clone())
            .header(ACCEPT, "application/vnd.github+json")
            .header(reqwest::header::USER_AGENT, crate::http::USER_AGENT)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .timeout(Duration::from_secs(20)))
    }
}

#[async_trait::async_trait]
impl GitHostingProvider for GitHub {
    async fn current_user(&self) -> Result<ForgeAccount, AppError> {
        let reply = transport::json::<User>(
            self.request(Method::GET, "/user", Operation::Read)?,
            Operation::Read,
            64 * 1024,
        )
        .await?;
        reply.body.try_into()
    }

    async fn repositories(&self, query: &RepositoryQuery) -> Result<ForgeRepositoryPage, AppError> {
        query.validate()?;
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|query| !query.is_empty());
        let page = query.page.to_string();
        let per_page = query.per_page.to_string();
        let pagination = [("page", page.as_str()), ("per_page", per_page.as_str())];
        let (repositories, has_next, total, incomplete) = if let Some(search) = search {
            if (query.page - 1) * query.per_page >= 1000 {
                return Err(AppError::domain(
                    "forge_invalid_request",
                    "GitHub search is limited to 1000 results",
                ));
            }
            let reply = transport::json::<Search>(
                self.request(Method::GET, "/search/repositories", Operation::Read)?
                    .query(&[("q", search)])
                    .query(&pagination),
                Operation::Read,
                4 * 1024 * 1024,
            )
            .await?;
            (
                reply.body.items,
                reply.has_next && query.page * query.per_page < 1000,
                Some(reply.body.total_count),
                reply.body.incomplete_results,
            )
        } else {
            let reply = transport::json::<Vec<Repository>>(
                self.request(Method::GET, "/user/repos", Operation::Read)?
                    .query(&[("sort", "updated"), ("direction", "desc")])
                    .query(&pagination),
                Operation::Read,
                4 * 1024 * 1024,
            )
            .await?;
            (reply.body, reply.has_next, None, false)
        };
        Ok(ForgeRepositoryPage {
            items: repositories
                .into_iter()
                .map(TryInto::try_into)
                .collect::<Result<_, _>>()?,
            next_page: (has_next && query.page < 1000).then_some(query.page + 1),
            total,
            incomplete,
        })
    }

    async fn create_issue(
        &self,
        repository: &str,
        issue: &NewIssue,
    ) -> Result<ForgeIssue, AppError> {
        repository_path(repository)?;
        issue.validate()?;
        let reply = transport::json::<Issue>(
            self.request(
                Method::POST,
                &format!("/repos/{repository}/issues"),
                Operation::Create,
            )?
            .json(issue),
            Operation::Create,
            1024 * 1024,
        )
        .await?;
        reply.body.into_forge(repository)
    }
}

fn repository_path(path: &str) -> Result<(), AppError> {
    let mut parts = path.split('/');
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    if parts.next().is_some_and(valid) && parts.next().is_some_and(valid) && parts.next().is_none()
    {
        Ok(())
    } else {
        Err(AppError::domain(
            "forge_invalid_repository",
            "Expected a GitHub owner/repository",
        ))
    }
}

#[derive(Deserialize)]
struct User {
    id: u64,
    login: String,
    name: Option<String>,
}

impl TryFrom<User> for ForgeAccount {
    type Error = AppError;
    fn try_from(user: User) -> Result<Self, Self::Error> {
        if user.id == 0
            || user.login.is_empty()
            || user.login.len() > 100
            || !user
                .login
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(transport::invalid_response());
        }
        Ok(Self {
            id: user.id.to_string(),
            login: user.login,
            name: user.name,
        })
    }
}

#[derive(Deserialize)]
struct Repository {
    id: u64,
    full_name: String,
    private: bool,
    default_branch: Option<String>,
    permissions: Option<Permissions>,
}
#[derive(Deserialize)]
struct Permissions {
    push: bool,
}
#[derive(Deserialize)]
struct Search {
    items: Vec<Repository>,
    total_count: u64,
    incomplete_results: bool,
}
#[derive(Deserialize)]
struct Issue {
    number: u64,
}

impl Issue {
    fn into_forge(self, repository: &str) -> Result<ForgeIssue, AppError> {
        if self.number == 0 || self.number > 9_007_199_254_740_991 {
            return Err(transport::write_unknown());
        }
        Ok(ForgeIssue {
            number: self.number,
            url: format!("https://github.com/{repository}/issues/{}", self.number),
        })
    }
}

impl TryFrom<Repository> for ForgeRepository {
    type Error = AppError;
    fn try_from(repo: Repository) -> Result<Self, Self::Error> {
        repository_path(&repo.full_name).map_err(|_| transport::invalid_response())?;
        if repo.id == 0 {
            return Err(transport::invalid_response());
        }
        Ok(Self {
            id: repo.id.to_string(),
            url: format!("https://github.com/{}", repo.full_name),
            clone_url: format!("https://github.com/{}.git", repo.full_name),
            path: repo.full_name,
            private: repo.private,
            default_branch: repo.default_branch,
            can_push: repo.permissions.map(|permissions| permissions.push),
        })
    }
}

#[cfg(test)]
#[path = "github_tests.rs"]
mod tests;
