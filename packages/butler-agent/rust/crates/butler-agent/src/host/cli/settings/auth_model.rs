//! Auth and model settings composed through the existing Models owner.

use std::{path::Path, process::ExitCode};

use serde_json::{Value, json};

use super::{CliError, Command, Options, ResolvedInstallation, path, report_error, report_success};
use crate::host::cli::chatgpt_login;
use butler_models::models::{self, chatgpt::SignInKind};

pub(super) fn auth_status(
    options: &Options,
    command: Command,
    data_root: &Path,
    installation: &ResolvedInstallation,
) -> ExitCode {
    let env_path = data_root.join(butler_platform::data_paths::ENVIRONMENT);
    let environment = match path::read_private_environment(installation, data_root, &env_path) {
        Ok(environment) => environment,
        Err(error) => return report_error(command.name(), options.json, &error),
    };
    let mut data = models::auth_status_with_environment(data_root, &environment);
    data["profilePath"] = Value::String(
        path::auth_profile_path(data_root, &environment)
            .display()
            .to_string(),
    );
    data["envPath"] = Value::String(env_path.display().to_string());
    data["redacted"] = Value::Bool(true);
    let human = format!(
        "Butler auth\nconfigured: {}\nmode: {}\nsource: {}\nsecrets: redacted",
        data["configured"].as_bool().unwrap_or(false),
        data["mode"].as_str().unwrap_or("missing"),
        data["source"].as_str().unwrap_or("none"),
    );
    report_success(options, command.name(), &data, &human)
}

pub(super) async fn auth_login(
    options: Options,
    command: Command,
    data_root: std::path::PathBuf,
    installation: ResolvedInstallation,
) -> ExitCode {
    if options.non_interactive {
        return report_error(
            command.name(),
            options.json,
            &CliError::invalid("auth login requires an interactive browser flow"),
        );
    }
    let kind = if options.legacy {
        SignInKind::Codex
    } else if options.new_account {
        SignInKind::NewAccount
    } else {
        SignInKind::Default
    };
    match chatgpt_login::run(installation, data_root, kind).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => report_error(
            command.name(),
            options.json,
            &CliError::failed("auth_login_failed", message.to_string()),
        ),
    }
}

pub(super) async fn auth_logout(
    options: &Options,
    command: Command,
    data_root: &Path,
    installation: &ResolvedInstallation,
) -> ExitCode {
    if !options.yes && !options.non_interactive {
        return report_error(
            command.name(),
            options.json,
            &CliError::invalid("auth logout requires --yes"),
        );
    }
    let Ok(owner) = chatgpt_login::open_auth_models(data_root.to_path_buf()).await else {
        return report_error(
            command.name(),
            options.json,
            &CliError::failed("auth_logout_failed", "ChatGPT sign-out could not start"),
        );
    };
    let signed_out = if options.legacy {
        owner.configuration.codex_sign_out().await
    } else {
        owner.configuration.chatgpt_sign_out().await
    };
    let revoked = match signed_out {
        Ok(revoked) => revoked,
        Err(code) => {
            return report_error(
                command.name(),
                options.json,
                &CliError::failed("auth_logout_failed", code),
            );
        }
    };
    let _ = installation;
    report_success(
        options,
        command.name(),
        &json!({"revoked":revoked,"redacted":true}),
        &format!("revoked: {revoked}"),
    )
}

pub(super) fn model_list(options: &Options, command: Command, data_root: &Path) -> ExitCode {
    let catalog = match models::ModelCatalog::open(data_root) {
        Ok(catalog) => catalog,
        Err(error) => {
            return report_error(
                command.name(),
                options.json,
                &CliError::invalid(error.to_string()),
            );
        }
    };
    let refs = catalog
        .model_refs()
        .into_iter()
        .filter(|model| model.starts_with("openai/"))
        .collect::<Vec<_>>();
    let data = json!({ "source": "model-catalog", "models": refs });
    report_success(options, command.name(), &data, &refs.join("\n"))
}

pub(super) async fn model_set(
    options: &Options,
    command: Command,
    data_root: &Path,
    installation: &ResolvedInstallation,
) -> ExitCode {
    let Some(requested) = options.positionals.get(2) else {
        return report_error(
            command.name(),
            options.json,
            &CliError::invalid("model set requires <provider/model>"),
        );
    };
    let parsed = models::parse_model_ref(requested);
    if parsed.source != models::ParsedModelRefSource::Namespaced || parsed.model_id.is_empty() {
        return report_error(
            command.name(),
            options.json,
            &CliError::invalid("model set requires canonical provider/model ref"),
        );
    }
    if let Err(error) = path::safe_data_file(
        installation,
        data_root,
        &data_root.join("butler.config.json"),
    ) {
        return report_error(command.name(), options.json, &error);
    }
    let owner = match chatgpt_login::open_auth_models(data_root.to_path_buf()).await {
        Ok(owner) => owner,
        Err(error) => {
            return report_error(
                command.name(),
                options.json,
                &CliError::failed("model_set_failed", error.to_string()),
            );
        }
    };
    let change = match owner.configuration.set_default_model(requested).await {
        Ok(change) => change,
        Err(error) => {
            return report_error(
                command.name(),
                options.json,
                &CliError::health(error.to_string()),
            );
        }
    };
    drop(owner);
    let data = json!({
        "oldModel": change.previous,
        "newModel": change.model.canonical_ref,
        "provider": change.model.provider_id,
        "model": change.model.model_id,
        "restartRecommended": true,
    });
    report_success(
        options,
        command.name(),
        &data,
        &format!(
            "Model set to {}. Restart recommended.",
            parsed.canonical_ref
        ),
    )
}
