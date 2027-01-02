//! A test's config, changed after its providers and profiles were resolved: the helpers the core's tests call
//! (moved out of `config.rs`, whose size is held by the shape budget; issue 131 adds `serve_cerebras`).

use super::*;

impl Config {
    /// A test's `[model]` served from a China-origin endpoint, after the
    /// providers were resolved (theseus-oejh3).
    pub(crate) fn serve_default_from_cn(&mut self) {
        let p = self.resolved.providers.get_mut("anthropic");
        p.expect("the implicit provider").api_base = "https://api.z.ai/api/anthropic".into();
    }

    /// A test whose GLM profiles were only a second, cheaper model
    /// (theseus-a1wvq.3): the `zai` provider served from a host vouched `us`,
    /// and `glm` and `glm53` on Claude Haiku 5.5, so the data floor lets them
    /// run. The profiles' names, their provider and its fake stay.
    pub(crate) fn serve_glm_unrestricted(&mut self) {
        let z = self
            .resolved
            .providers
            .get_mut("zai")
            .expect("the zai provider");
        z.api_base = "https://llm-proxy.example.com/anthropic".into();
        z.origin = Some(crate::catalog::ModelOrigin::Us);
        for name in ["glm", "glm53"] {
            let p = self.resolved.profiles.get_mut(name).expect("the profile");
            p.model = UNRESTRICTED_SECOND.into();
        }
    }

    /// A test's resolved output cap, kept in step with its source profile.
    pub(crate) fn cap_profile_output(&mut self, name: &str, cap: u32) {
        self.resolved
            .profiles
            .get_mut(name)
            .expect("the profile")
            .max_output_tokens = Some(cap);
        if let Some(raw) = self.profiles.get_mut(name) {
            raw.max_output_tokens = Some(cap);
        }
    }

    /// Every profile with these words of its own in the header.
    pub(crate) fn every_profile_says(&mut self, words: &str) {
        for p in self.resolved.profiles.values_mut() {
            p.system = Some(words.into());
        }
    }

    /// A test's profile `name`, a copy of `like` (theseus-a1wvq.8's
    /// `dsflash`, GLM's model on the `zai` fake).
    pub(crate) fn copy_profile(&mut self, name: &str, like: &str) {
        let p = self.resolved.profiles[like].clone();
        self.resolved.profiles.insert(name.into(), p);
    }

    /// A test's profile `name` on `model`, as its resolved settings (issue 149).
    pub(crate) fn set_profile_model(&mut self, name: &str, model: &str) {
        self.resolved
            .profiles
            .get_mut(name)
            .expect("a configured profile")
            .model = model.into();
    }

    /// A test's profile `name` at `effort`, as its resolved settings.
    pub(crate) fn set_profile_effort(&mut self, name: &str, effort: Option<Effort>) {
        self.resolved
            .profiles
            .get_mut(name)
            .expect("a configured profile")
            .effort = effort;
    }

    /// A test's `dsflash` profile: Flash on the `deepseek` provider, whose key
    /// is a real-looking `op://` reference (the template's is a placeholder).
    pub(crate) fn serve_deepseek_flash(&mut self) {
        self.copy_profile("dsflash", "sonnet");
        let p = self.resolved.profiles.get_mut("dsflash").expect("copied");
        p.provider = "deepseek".into();
        p.model = "deepseek-flash".into();
        self.name_every_provider_key();
    }

    /// A test's providers' keys named by real-looking `op://` references: the
    /// template's are placeholders, and `provider_without_key` reads a
    /// placeholder as no key, so a pick on one is a fallback. A test that
    /// expects a pick to run (a job's, a reviewer's) calls this.
    pub(crate) fn name_every_provider_key(&mut self) {
        for k in ["anthropic_api_key", "zai_api_key", "deepseek_api_key"] {
            self.secrets
                .insert(k.into(), "op://test-vault/item/notesPlain".into());
        }
    }

    /// A test's config without profile `name`.
    pub(crate) fn remove_profile(&mut self, name: &str) {
        self.resolved.profiles.remove(name);
    }

    /// A test's `glm` profile on `model` (US origin, on the `zai` fake), a
    /// second provider with a model of its own (theseus-a1wvq.10).
    pub(crate) fn serve_glm_as(&mut self, model: &str) {
        self.serve_glm_unrestricted();
        self.resolved
            .profiles
            .get_mut("glm")
            .expect("the profile")
            .model = model.into();
    }

    /// A test's `haiku` profile on a model the catalog has no price for.
    pub(crate) fn unprice_haiku(&mut self) {
        self.resolved
            .profiles
            .get_mut("haiku")
            .expect("the haiku profile")
            .model = "claude-unpriced-9".into();
    }

    /// A test's `zai` provider vouched of `origin`.
    pub(crate) fn vouch_zai(&mut self, origin: crate::catalog::ModelOrigin) {
        let z = self
            .resolved
            .providers
            .get_mut("zai")
            .expect("the zai provider");
        z.origin = Some(origin);
    }

    /// A test's Cerebras provider (`kind = "openai_chat"`, its key named) on `plan` (none: the smallest published,
    /// by default), and a `gpt_oss` profile on gpt-oss-120b with its output at 8,192 (issue 131). The catalog
    /// lays the plan when the core is built.
    pub(crate) fn serve_cerebras(&mut self, plan: Option<&str>) {
        self.secrets.insert(
            "cerebras_api_key".into(),
            "op://test-vault/item/notesPlain".into(),
        );
        self.resolved.providers.insert(
            "cerebras".into(),
            ProviderConfig {
                api_base: "https://api.cerebras.ai/v1".into(),
                api_key_secret: "cerebras_api_key".into(),
                kind: ProviderKind::OpenAiChat,
                timeouts: None,
                origin: Some(crate::catalog::ModelOrigin::Us),
                plan: plan.map(str::to_string),
                plans: BTreeMap::new(),
            },
        );
        let mut p = self.resolved.profiles["haiku"].clone();
        p.provider = "cerebras".into();
        p.model = crate::catalog::cerebras::GPT_OSS.into();
        p.max_output_tokens = Some(8_192);
        p.effort = Some(Effort::Low);
        self.resolved.profiles.insert("gpt_oss".into(), p);
    }

    /// A test's profile `name` with its output capped at `tokens` (issue 131: the owner's `gpt_oss` takes 2,048).
    pub(crate) fn set_max_output(&mut self, name: &str, tokens: u32) {
        let p = self.resolved.profiles.get_mut(name).expect("the profile");
        p.max_output_tokens = Some(tokens);
    }

    /// A test's profile `name` with a working window of `tokens` (issue 131).
    pub(crate) fn set_working_window(&mut self, name: &str, tokens: u64) {
        let p = self.resolved.profiles.get_mut(name).expect("the profile");
        p.working_window_tokens = Some(tokens);
    }

    /// A test's profile `name` offering only `tools` (issue 132).
    pub(crate) fn set_profile_tools(&mut self, name: &str, tools: &[&str]) {
        let p = self.resolved.profiles.get_mut(name).expect("the profile");
        p.tools = Some(tools.iter().map(|t| t.to_string()).collect());
    }
}
