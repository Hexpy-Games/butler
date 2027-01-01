use super::contracts::{AuthorityResult, PrincipalAuthority};
use crate::btcc::{
    CommandRule, FolderEntry, PermissionRuleRow, PermissionRules, RuleEffect, allow_kind,
};
use std::path::PathBuf;

impl PrincipalAuthority {
    pub async fn line_allowed(&self, owner: String, command: String) -> AuthorityResult<bool> {
        self.in_read(move |repo| repo.line_allowed(&owner, &command))
            .await
    }

    pub async fn permission_rules(
        &self,
        owner: Option<String>,
    ) -> AuthorityResult<PermissionRules> {
        self.in_read(move |repo| {
            let mut rules = PermissionRules::default();
            for row in repo.permission_rules(Some(owner.as_deref()))? {
                if let Some(kind) = allow_kind(row.kind) {
                    let ask = row.effect == "ask";
                    rules.folder_entries.push(FolderEntry {
                        kind,
                        folder: PathBuf::from(&row.pattern),
                        ask,
                    });
                    if ask {
                        continue;
                    }
                }
                if row.kind == "folder" {
                    rules.folders.push(PathBuf::from(row.pattern));
                } else if row.kind == "read_folder" {
                    rules.read_folders.push(PathBuf::from(row.pattern));
                } else if row.kind == "write_folder" {
                    rules.write_folders.push(PathBuf::from(row.pattern));
                } else if row.kind == "command_folder" {
                    rules.command_folders.push(PathBuf::from(row.pattern));
                } else {
                    rules.commands.push(CommandRule {
                        effect: if row.effect == "allow" {
                            RuleEffect::Allow
                        } else {
                            RuleEffect::Deny
                        },
                        prefix: row.pattern.split(' ').map(str::to_owned).collect(),
                    });
                }
            }
            Ok(rules)
        })
        .await
    }

    pub async fn list_permission_rules(&self) -> AuthorityResult<Vec<PermissionRuleRow>> {
        self.in_read(|repo| repo.permission_rules(None)).await
    }

    pub async fn add_permission_rule(&self, row: PermissionRuleRow) -> AuthorityResult<()> {
        self.in_lane(move |repo| repo.add_permission_rule(&row))
            .await
    }

    pub async fn revoke_permission_rule(&self, rule_id: String) -> AuthorityResult<()> {
        let clock = self.clock.clone();
        self.in_lane(move |repo| repo.revoke_permission_rule(&rule_id, &clock()))
            .await
    }
}
