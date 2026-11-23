use super::*;
use serde_json::{json, Value};

#[test]
fn credentials_and_routes_are_separate() {
    for token in ["", "********", "token\r\nInjected: bad"] {
        assert_eq!(
            GitHub::new(token).unwrap_err().code(),
            "forge_invalid_token"
        );
    }
    let github = GitHub::new("test-only-private-token").unwrap();
    assert!(!format!("{github:?}").contains("test-only-private-token"));
    let request = github
        .request(Method::GET, "/search/repositories", Operation::Read)
        .unwrap()
        .query(&[("q", "科研 & owner=other"), ("page", "2")])
        .build()
        .unwrap();
    assert_eq!(request.url().host_str(), Some("api.github.com"));
    assert_eq!(
        request
            .url()
            .query_pairs()
            .find(|(name, _)| name == "q")
            .unwrap()
            .1,
        "科研 & owner=other"
    );
    assert!(request.headers()[AUTHORIZATION].is_sensitive());
    assert!(!format!("{request:?}").contains("test-only-private-token"));
    for path in ["owner", "a/b/c", "a/..", "../repo", "a/repo?x=1", "a/%2F"] {
        assert!(repository_path(path).is_err());
    }
    assert!(repository_path("org-1/paper.v2_test").is_ok());
    for (page, per_page) in [(0, 50), (1, 0), (1001, 50), (1, 101)] {
        assert!(RepositoryQuery {
            search: None,
            page,
            per_page
        }
        .validate()
        .is_err());
    }
}

#[test]
fn issue_boundaries_and_receipts_are_safe() {
    let valid = NewIssue {
        title: "测试问题".into(),
        body: "正文\n```rust\n\"quoted\"\n```".into(),
        labels: vec!["bug".into()],
    };
    assert!(valid.validate().is_ok());
    for title in ["".into(), "  ".into(), "x\ny".into(), "x".repeat(257)] {
        assert!(NewIssue {
            title,
            body: String::new(),
            labels: vec![]
        }
        .validate()
        .is_err());
    }
    assert!(NewIssue {
        title: "ok".into(),
        body: "x".repeat(65_537),
        labels: vec![]
    }
    .validate()
    .is_err());
    assert!(NewIssue {
        title: "ok".into(),
        body: String::new(),
        labels: vec![" ".into()]
    }
    .validate()
    .is_err());
    assert_eq!(
        Issue { number: 23 }.into_forge("org/paper").unwrap().url,
        "https://github.com/org/paper/issues/23"
    );
    for number in [0, 9_007_199_254_740_992] {
        assert_eq!(
            Issue { number }.into_forge("org/paper").unwrap_err().code(),
            "forge_write_unknown"
        );
    }
}

#[test]
fn repository_metadata_does_not_supply_arbitrary_urls_or_permissions() {
    let decoded: Repository = serde_json::from_value(json!({"id":42,"full_name":"org/paper","private":true,"default_branch":null,"clone_url":"https://untrusted.example/token","token":"private"})).unwrap();
    let repo: ForgeRepository = decoded.try_into().unwrap();
    assert_eq!(repo.clone_url, "https://github.com/org/paper.git");
    assert_eq!(repo.can_push, None);
    assert_eq!(repo.default_branch, None);
    assert!(serde_json::to_value(repo).unwrap().get("token").is_none());
}

#[test]
fn post_request_preserves_unicode_and_targets_only_the_issue_endpoint() {
    let issue = NewIssue {
        title: "问题 \"quoted\"".into(),
        body: "正文\n第二行".into(),
        labels: vec!["bug".into(), "中文".into()],
    };
    let request = GitHub::new("test-only-token")
        .unwrap()
        .request(Method::POST, "/repos/org/paper/issues", Operation::Create)
        .unwrap()
        .json(&issue)
        .build()
        .unwrap();
    assert_eq!(request.method(), Method::POST);
    assert_eq!(
        request.url().as_str(),
        "https://api.github.com/repos/org/paper/issues"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(request.body().unwrap().as_bytes().unwrap()).unwrap(),
        serde_json::to_value(&issue).unwrap()
    );
}
