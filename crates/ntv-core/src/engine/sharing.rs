use super::*;

impl Context {
    pub fn share(
        &self,
        path: &Path,
        principal: &str,
        kind: PrincipalKind,
        effect: RuleEffect,
        read: bool,
        write: bool,
    ) -> Result<()> {
        self.require_owner()?;
        self.require_writable()?;
        if !valid_principal(principal) || (!read && !write) {
            return Err(Error::InvalidPrincipal);
        }
        let normalized = normalize_relative(path, true)?;
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let state = self.store.state()?;
        let mut policy = self.view_policy()?;
        policy
            .principals
            .entry(principal.to_owned())
            .or_insert(Principal {
                name: principal.to_owned(),
                kind,
            });
        policy.rules.retain(|rule| {
            !(rule.principal == principal
                && rule.path == normalized
                && rule.read == read
                && rule.write == write)
        });
        *policy.revisions.entry(principal.to_owned()).or_default() += 1;
        policy.rules.push(Rule {
            principal: principal.to_owned(),
            path: normalized.clone(),
            effect,
            read,
            write,
        });
        let action = if policy
            .rules
            .last()
            .is_some_and(|rule| rule.effect == RuleEffect::Allow)
        {
            "share"
        } else {
            "protect"
        };
        let (state_after, required) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            action,
            "update path visibility",
            vec![normalized],
        )?;
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: None,
            locator_updates: Vec::new(),
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates: vec![Store::mutable_update(
                "policies/current.json".into(),
                &policy,
            )?],
        })
    }
}

impl Context {
    pub(super) fn install_metadata_operation(
        &self,
        state: &State,
        actor: &str,
        action: &str,
        intent: &str,
        paths: Vec<String>,
    ) -> Result<(State, Vec<String>)> {
        let mut required = Vec::new();
        // An unchanged save keeps the attachments given with it; labels
        // alone (a `work run` that changed nothing) are not kept.
        let evidence = if action == "save_receipt" {
            self.store
                .take_evidence(state.next_operation, &mut required)?
                .filter(|e| !e.attachments.is_empty())
        } else {
            None
        };
        self.install_recorded_operation(state, actor, action, intent, paths, evidence, required)
    }

    /// A metadata operation carrying `evidence` (a review decision, or an
    /// unchanged save's attachments), after `required` prerequisites.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn install_recorded_operation(
        &self,
        state: &State,
        actor: &str,
        action: &str,
        intent: &str,
        paths: Vec<String>,
        evidence: Option<crate::model::Evidence>,
        mut required: Vec<String>,
    ) -> Result<(State, Vec<String>)> {
        let operation = Operation {
            combined: None,
            message: None,
            navigation: None,
            evidence,
            attribution: self.store.operation_attribution()?,
            format: FORMAT_VERSION,
            sequence: state.next_operation,
            actor: actor.into(),
            action: action.into(),
            intent: intent.into(),
            time: Store::now(),
            affected_paths: paths,
            base_state: Some(state.head),
            resulting_state: Some(state.head),
        };
        required.push(self.store.install_operation(&operation)?);
        let mut state_after = state.clone();
        state_after.transaction_version += 1;
        state_after.next_operation += 1;
        Ok((state_after, required))
    }
}
