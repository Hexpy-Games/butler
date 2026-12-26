//! What reaches the CLI from the agent's own environment and settings.

use std::time::Duration;

use butler_e2e::e2e::{HarnessError, gateway::turn_state, scenario::Setup};
use serde_json::{Value, json};

use super::{claude_model, logged, start_claude};

/// Sign-in, certificates, proxy and network, Windows shells and the temp
/// folder: the `CLAUDE*` names a user's setup needs.
const KEPT: [&str; 22] = [
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_REFRESH_TOKEN",
    "CLAUDE_CODE_OAUTH_SCOPES",
    "CLAUDE_CODE_CERT_STORE",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_DISABLE_MTLS_RELOAD_ON_STALE_CONNECTION",
    "CLAUDE_CODE_DISABLE_LOOPED_CROSS_CERT_DROP",
    "CLAUDE_CODE_DISABLE_SELF_NAMED_CERT_DROP",
    "CLAUDE_CODE_HTTP_PROXY",
    "CLAUDE_CODE_HTTPS_PROXY",
    "CLAUDE_CODE_PROXY_RESOLVES_HOSTS",
    "CLAUDE_CODE_DISABLE_PROXY_SCHEME_REPAIR",
    "CLAUDE_CODE_DISABLE_RESPONSE_COMPRESSION",
    "CLAUDE_CODE_GZIP_REQUEST_BODIES",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "CLAUDE_CODE_GIT_BASH_PATH",
    "CLAUDE_CODE_USE_POWERSHELL_TOOL",
    "CLAUDE_CODE_TMPDIR",
];

/// Keys, and switches that would load personal code or skip Butler's hook,
/// one of them a name no CLI has.
const WITHHELD: [&str; 13] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "OPENAI_API_KEY",
    "BUTLER_TAVILY_API_KEY",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_SIMPLE",
    "CLAUDE_CODE_SAFE_MODE",
    "CLAUDE_CODE_PLUGIN_DIRS",
    "CLAUDE_PLUGIN_ROOT",
    "CLAUDECODE",
    "CCR_UPSTREAM_PROXY_ENABLED",
    "CLAUDE_CODE_INVENTED_SWITCH",
];

/// Butler's own variables for a turn.
fn turn_variables() -> Value {
    json!({
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
        "CLAUDE_CODE_DISABLE_FILE_MENTIONS": "1",
        "CLAUDE_CODE_PLUGIN_DIRS": "",
        "CLAUDE_CODE_SAFE_MODE": "",
        "CLAUDE_CODE_SIMPLE": "",
    })
}

/// CLA-05: the CLI gets no key, Butler setting or personal `CLAUDE*` switch
/// from the agent, keeps what signs in and connects, reads no settings files,
/// has Butler's variables over the user's own `env`, and its hook fails closed.
#[tokio::test]
async fn cla_05_isolated_environment_and_settings() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut setup = Setup::new("CLA-05")?
        .without_credential()
        .model(claude_model());
    for name in WITHHELD.iter().chain(&KEPT) {
        setup = setup.env(name, "dummy");
    }
    let setup = setup
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("NODE_EXTRA_CA_CERTS", "dummy.pem");
    let (s, log_path) = start_claude(setup, json!([[{ "say": "done" }]])).await?;
    let turn_id = s.gw.say_turn("general", "Say done").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());

    let env = logged(&log_path, "env")?[0].clone();
    let names: Vec<&str> = env.split(',').collect();
    assert!(names.contains(&"BUTLER_TURN_TOKEN"), "{names:?}");
    let ours = turn_variables();
    let ours = ours.as_object().expect("object");
    let mut claude: Vec<&str> = KEPT
        .into_iter()
        .chain(ours.keys().map(String::as_str))
        .collect();
    claude.sort_unstable();
    let arrived: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| name.starts_with("CLAUDE") || name.starts_with("CCR_"))
        .collect();
    assert_eq!(arrived, claude);
    for name in WITHHELD {
        assert!(ours.contains_key(name) || !names.contains(&name), "{name}");
    }
    assert_eq!(
        logged(&log_path, "kept_env")?,
        ["HTTPS_PROXY,NODE_EXTRA_CA_CERTS"]
    );
    for key in ["turn_env", "settings_env"] {
        let value: Value = serde_json::from_str(&logged(&log_path, key)?[0])?;
        assert_eq!(value, turn_variables(), "{key}");
    }
    let log_text = std::fs::read_to_string(&log_path)?;
    for line in ["setting_sources=[]", "on_failure=block"] {
        assert!(log_text.lines().any(|logged| logged == line), "{log_text}");
    }
    s.finish().await
}
