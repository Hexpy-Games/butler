use serde::Serialize;

/// `GET /setup/external-clis` and Claude login action responses.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExternalClisView {
    pub clis: Vec<ExternalCliView>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExternalCliView {
    pub id: &'static str,
    pub label: &'static str,
    pub status: ExternalCliStatus,
    pub version: Option<String>,
    pub min_version: &'static str,
    pub can_sign_in: bool,
    pub login: Option<ExternalCliLoginView>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalCliStatus {
    Ready,
    SignedOut,
    UpdateRequired,
    NotInstalled,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ExternalCliLoginView {
    pub status: ExternalCliLoginStatus,
    pub auth_url: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalCliLoginStatus {
    Pending,
    Failed,
}
