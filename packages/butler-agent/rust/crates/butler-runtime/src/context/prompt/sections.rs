use crate::context::{ContextError, ContextResult};
use butler_turn::btcc::{ContextAssembly, ContextSection, TurnRequest};
use butler_turn::workspace::{SessionRole, StoredSessionBinding};

use super::cache::live_configuration_hash;
use super::files::{
    bounded_persona, build_rules_section, prompt_config, prompt_eol, prompt_persona,
    read_text_if_exists, resolve_language, resource_path,
};
use super::runtime::{
    RuntimeStateInput, attachment_references, current_attachments, current_input, runtime_state,
    section,
};
use super::{PromptAssembler, PromptProjectionInput, SharedAssemblyInput};
use crate::context::ContextCode;

pub(crate) fn is_memory_section(section: &ContextSection) -> bool {
    matches!(
        section.id.as_str(),
        "personalization-profile"
            | "profile-projection"
            | "first-chat-onboarding"
            | "hot-cache"
            | "project-memory"
    ) || matches!(
        section.projection_class.as_str(),
        "recent_feedback" | "optional_hot_cache"
    )
}

impl PromptAssembler {
    pub(super) fn runtime_system_context(&self) -> ContextResult<Vec<ContextSection>> {
        let mut sections = Vec::new();
        let contract = read_text_if_exists(&resource_path(
            &self.paths,
            &["prompts", "runtime-system-contract.md"],
        ))?
        .unwrap_or_default();
        let content = format!(
            "{contract}\n## Host Environment\n{}\nUse paths and commands for this OS. Do not assume macOS paths or commands on Windows or Linux.",
            butler_platform::launcher::runtime_prompt_environment(),
        );
        push(
            &mut sections,
            "runtime-system-contract",
            "Runtime System Contract",
            Some(content),
            "static_context",
            "profile",
            "user",
        );
        Ok(sections)
    }

    pub(super) fn static_context(
        &self,
        binding: &StoredSessionBinding,
    ) -> ContextResult<Vec<ContextSection>> {
        let mut sections = self.runtime_system_context()?;
        let (title, file) = if matches!(binding.role, SessionRole::Butler) {
            ("Butler Role Rules", "butler.md")
        } else {
            ("Steward Role Rules", "steward.md")
        };
        push(
            &mut sections,
            "role",
            title,
            read_text_if_exists(&resource_path(&self.paths, &["prompts", file]))?,
            "static_context",
            "profile",
            "user",
        );
        if binding.is_chats() {
            push(
                &mut sections,
                "chats-reply-rules",
                "Chats Reply Rules",
                read_text_if_exists(&resource_path(&self.paths, &["prompts", "chats.md"]))?,
                "static_context",
                "profile",
                "user",
            );
        }
        Ok(sections)
    }

    pub(super) async fn runtime_assembly(
        &self,
        binding: &StoredSessionBinding,
        request: &TurnRequest,
    ) -> ContextResult<ContextAssembly> {
        let projection = PromptProjectionInput {
            session_id: &binding.session_id,
            project_id: binding.project_id.as_deref(),
        };
        let main = self.dependencies.profile.main_settings();
        let mut role_configuration = Vec::new();
        if !matches!(binding.role, SessionRole::Butler) {
            push(
                &mut role_configuration,
                "steward-config",
                "Steward Prompt",
                read_text_if_exists(&self.paths.data_root.join("config").join("steward.md"))?,
                "live_configuration",
                "optional_hot_cache",
                if binding.project_id.is_some() {
                    "project"
                } else {
                    "session"
                },
            );
        }
        if matches!(binding.role, SessionRole::Butler)
            && let Some(persona) = prompt_persona(&self.paths.data_root, main.as_ref())?
        {
            role_configuration.push(active_persona_reminder(&persona));
        }
        check_cancelled(request)?;
        push(
            &mut role_configuration,
            "personalization-profile",
            "Personalization Profile",
            self.dependencies
                .profile
                .naming_profile(&projection)
                .await?,
            "live_configuration",
            "profile",
            "user",
        );
        let onboarding = if matches!(binding.role, SessionRole::Butler) {
            check_cancelled(request)?;
            let config = prompt_config(&self.paths.data_root, main.as_ref())?;
            let persona = prompt_persona(&self.paths.data_root, main.as_ref())?;
            let language = resolve_language(
                self.environment.response_language_override.as_deref(),
                self.environment.response_language.as_deref(),
                &config,
                persona.as_deref(),
            );
            self.dependencies
                .profile
                .first_chat_onboarding(&projection, language)
                .await?
        } else {
            None
        };
        check_cancelled(request)?;
        let runtime_profile = self
            .dependencies
            .profile
            .runtime_profile(&projection)
            .await?;
        push(
            &mut role_configuration,
            "profile-projection",
            "Profile Projection",
            runtime_profile,
            "live_configuration",
            "profile",
            "user",
        );
        let mut common = self
            .shared_assembly(SharedAssemblyInput {
                binding,
                request,
                role_configuration,
            })
            .await?;
        push(
            &mut common.runtime_state,
            "first-chat-onboarding",
            "First-Chat Onboarding",
            onboarding,
            "runtime_state",
            "profile",
            "user",
        );

        check_cancelled(request)?;
        let project_memory = self
            .dependencies
            .cognition
            .project_capsule(&projection)
            .await?;
        check_cancelled(request)?;
        let hot_cache = self
            .dependencies
            .cognition
            .generation_hot_cache(&projection)
            .await?;
        check_cancelled(request)?;
        push(
            &mut common.retrieved_context,
            "hot-cache",
            "Hot Cache",
            hot_cache,
            "retrieved_context",
            "optional_hot_cache",
            if binding.project_id.is_some() {
                "project"
            } else {
                "user"
            },
        );
        push(
            &mut common.retrieved_context,
            "project-memory",
            "Project Memory",
            project_memory,
            "retrieved_context",
            "optional_hot_cache",
            "project",
        );
        common.static_context = self.static_context(binding)?;
        if let Some(section) = current_attachments(request, binding) {
            common.working_context.push(section);
        }
        common.current_input.push(current_input(request));
        common.references = attachment_references(request);
        Ok(common)
    }

    pub(super) async fn shared_assembly(
        &self,
        input: SharedAssemblyInput<'_>,
    ) -> ContextResult<ContextAssembly> {
        let mut live = self.shared_live_configuration(&input).await?;
        live.extend(input.role_configuration);
        let hash = live_configuration_hash(&live)?;
        let main = self.dependencies.profile.main_settings();
        let config = prompt_config(&self.paths.data_root, main.as_ref())?;
        check_cancelled(input.request)?;
        let status = self
            .dependencies
            .cognition
            .project_capsule_status(input.binding, &input.request.preparation_cancellation)
            .await?;
        let response_config = prompt_config(&self.paths.data_root, main.as_ref())?;
        let response_persona = prompt_persona(&self.paths.data_root, main.as_ref())?;
        let language = resolve_language(
            self.environment.response_language_override.as_deref(),
            self.environment.response_language.as_deref(),
            &response_config,
            response_persona.as_deref(),
        );
        Ok(ContextAssembly {
            static_context: self.runtime_system_context()?,
            live_configuration: live,
            runtime_state: vec![runtime_state(RuntimeStateInput {
                binding: input.binding,
                request: input.request,
                config: &config,
                environment: &self.environment,
                clock: self.dependencies.clock.as_ref(),
                response_language: language,
                live_config_hash: &hash,
                project_status: status,
            })?],
            working_context: Vec::new(),
            retrieved_context: Vec::new(),
            current_input: Vec::new(),
            references: Vec::new(),
            live_config_hash: hash,
        })
    }

    async fn shared_live_configuration(
        &self,
        input: &SharedAssemblyInput<'_>,
    ) -> ContextResult<Vec<ContextSection>> {
        let mut live = Vec::new();
        let main = self.dependencies.profile.main_settings();
        let eol = prompt_eol(&self.paths, main.as_ref())?;
        push(
            &mut live,
            "eol",
            "Butler Operating Ethos / EOL",
            eol,
            "live_configuration",
            "profile",
            "user",
        );
        if let Some(rules) = build_rules_section(
            &self.paths.memory_rules_root,
            input.binding,
            self.dependencies.cognition.as_ref(),
        )
        .await?
        {
            live.push(rules);
        }
        let projection = PromptProjectionInput {
            session_id: &input.binding.session_id,
            project_id: input.binding.project_id.as_deref(),
        };
        check_cancelled(input.request)?;
        for feedback in self
            .dependencies
            .cognition
            .scoped_feedback(&projection)
            .await?
        {
            if feedback.content.is_empty() {
                continue;
            }
            let id = if feedback.scope_kind == "user" {
                "feedback-buffer".into()
            } else {
                format!("{}-feedback-buffer", feedback.scope_kind)
            };
            live.push(section(
                &id,
                if feedback.scope_kind == "user" {
                    "What I learned from past work"
                } else {
                    "What I learned in this project"
                },
                feedback.content,
                "live_configuration",
                "recent_feedback",
                &feedback.scope_kind,
            ));
        }
        if let Some(instructions) = super::project_instructions::snapshot(
            input.binding,
            &self.paths.data_root,
            self.project_instructions.clone(),
        )
        .await
        {
            live.push(instructions);
        }
        Ok(live)
    }
}

fn active_persona_reminder(persona: &str) -> ContextSection {
    let persona = bounded_persona(persona);
    let content = [
        "Use this current persona for every user-facing answer in this turn.",
        "Use the configured Assistant Response Language from the Turn Environment by default. Follow the user's explicit request to answer or translate into another language instead.",
        "Preserve the persona's tone and signature speech patterns; translate or adapt that voice into the configured response language, or the language explicitly requested by the user.",
        "For long answers, carry the persona through section bodies and the closing, not only the opening sentence.",
        "Do not let tool, review, or report formatting instructions erase the persona.",
        "",
        &persona,
    ]
    .join("\n");
    section(
        "active-persona-reminder",
        "Active Persona Reminder",
        content,
        "live_configuration",
        "profile",
        "user",
    )
}

fn push(
    sections: &mut Vec<ContextSection>,
    id: &str,
    title: &str,
    content: Option<String>,
    region: &str,
    projection: &str,
    scope: &str,
) {
    if let Some(content) = content.filter(|value| !value.is_empty()) {
        sections.push(section(id, title, content, region, projection, scope));
    }
}

fn check_cancelled(request: &TurnRequest) -> ContextResult<()> {
    if request.preparation_cancellation.is_cancelled() {
        Err(ContextError::new(
            ContextCode::PromptAssemblyCancelled,
            "Prompt assembly was cancelled",
        ))
    } else {
        Ok(())
    }
}
