use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub enum ReviewTarget {
    WorkingTree,
    Branch(String),
    Commit(String),
}

impl ReviewTarget {
    pub(crate) fn params(&self) -> Value {
        match self {
            Self::WorkingTree => json!({"type":"uncommittedChanges"}),
            Self::Branch(branch) => json!({"type":"baseBranch","branch":branch}),
            Self::Commit(sha) => json!({"type":"commit","sha":sha}),
        }
    }

    pub(crate) fn title(&self) -> String {
        match self {
            Self::WorkingTree => "Uncommitted changes".into(),
            Self::Branch(branch) => format!("Compare {branch}"),
            Self::Commit(sha) => format!("Commit {}", sha.chars().take(10).collect::<String>()),
        }
    }
}
