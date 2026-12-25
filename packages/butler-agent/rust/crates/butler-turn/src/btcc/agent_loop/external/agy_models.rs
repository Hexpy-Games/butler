//! The most recent model list reported by the Antigravity CLI.

use std::collections::BTreeMap;

use parking_lot::RwLock;
use serde::Serialize;
use tokio::sync::Mutex;

use super::cli_path::cli_program;
use super::cli_status::{AGY_ID, CommandRun, run_probe_command};

const LEVELS: [&str; 4] = ["low", "medium", "high", "xhigh"];
static MODELS: RwLock<Option<Vec<AgyModel>>> = RwLock::new(None);
static REFRESH: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Serialize)]
pub struct AgyModel {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
}

pub fn agy_models() -> Option<Vec<AgyModel>> {
    MODELS.read().clone()
}

pub async fn refresh_agy_models() {
    let Ok(_guard) = REFRESH.try_lock() else {
        // A catalog read can wait for a refresh already started from Settings.
        let _guard = REFRESH.lock().await;
        return;
    };
    let Some(program) = cli_program(AGY_ID).await else {
        return;
    };
    if let CommandRun::Exited {
        success: true,
        stdout,
    } = run_probe_command(&program, &["models"], None).await
    {
        let models = parse_models(&String::from_utf8_lossy(&stdout));
        if !models.is_empty() {
            *MODELS.write() = Some(models);
        }
    }
}

fn parse_models(output: &str) -> Vec<AgyModel> {
    let mut models = BTreeMap::new();
    for line in output.lines() {
        let Some((id, label)) = line.split_once('\t') else {
            continue;
        };
        let (id, label) = (id.trim(), label.trim());
        if id.is_empty() || label.is_empty() {
            continue;
        }
        let (base, effort, label) = match id.rsplit_once('-') {
            Some((base, effort)) if !base.is_empty() && LEVELS.contains(&effort) => {
                let label = label
                    .rsplit_once(" (")
                    .filter(|(_, suffix)| {
                        suffix
                            .strip_suffix(')')
                            .is_some_and(|level| level.eq_ignore_ascii_case(effort))
                    })
                    .map_or(label, |(label, _)| label);
                (base, effort, label)
            }
            _ => (id, "none", label),
        };
        let model = models.entry(base).or_insert_with(|| AgyModel {
            id: base.to_owned(),
            label: label.to_owned(),
            efforts: Vec::new(),
        });
        if !model.efforts.iter().any(|existing| existing == effort) {
            model.efforts.push(effort.to_owned());
        }
    }
    models
        .into_values()
        .map(|mut model| {
            model
                .efforts
                .sort_by_key(|effort| LEVELS.iter().position(|level| level == effort));
            model
        })
        .collect()
}
