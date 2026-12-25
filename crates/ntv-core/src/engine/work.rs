use super::*;

impl Context {
    pub fn work(
        &self,
        intent: &str,
        principal: &str,
        requested_name: Option<&str>,
    ) -> Result<WorkResult> {
        self.work_scoped(intent, principal, requested_name, None, Default::default())
    }

    pub fn work_scoped(
        &self,
        intent: &str,
        principal: &str,
        requested_name: Option<&str>,
        scope: Option<crate::authorization::TaskScope>,
        identity: crate::authorization::AuditIdentity,
    ) -> Result<WorkResult> {
        self.require_owner()?;
        self.require_writable()?;
        // The new directory finds its history through the registry.
        self.require_its_data_directory()?;
        if intent.trim().is_empty()
            || !valid_principal(principal)
            || principal == self.project.owner
        {
            return Err(Error::InvalidPrincipal);
        }
        let _lock = self.store.lock()?;
        self.store.recover()?;
        let name = requested_name.map(slug).unwrap_or_else(|| slug(intent));
        if name.is_empty()
            || self
                .store
                .root
                .join("sessions")
                .join(format!("{name}.json"))
                .exists()
        {
            return Err(Error::InvalidWork);
        }
        let state = self.store.state()?;
        let mut policy = self.view_policy()?;
        policy
            .principals
            .entry(principal.to_owned())
            .or_insert(Principal {
                name: principal.to_owned(),
                kind: PrincipalKind::Agent,
            });
        let mut ceiling = crate::authorization::TaskScope::from_policy(&policy, principal);
        ceiling.operations = policy
            .capabilities
            .get(principal)
            .cloned()
            .unwrap_or_else(crate::authorization::default_capabilities);
        let scope = scope
            .unwrap_or_else(|| crate::authorization::TaskScope::from_policy(&policy, principal));
        scope.require_subset(&ceiling)?;
        let execution_id = Uuid::new_v4();
        let instance = self.project.instance_id.ok_or(Error::UpgradeRequired)?;
        let scoped_policy = crate::scope::intersect_policy(&policy, principal, &scope, None);
        let base = self.store.snapshot_manifest(state.head)?;
        let projected = delivered_project(&base, &scoped_policy, &self.project.owner, principal);
        let (projection_digest, projection_path) = self.store.install_manifest(&projected)?;
        let view_id = Uuid::new_v4();
        let session_id = Uuid::new_v4();
        let materialized = data_root()?
            .join("views")
            .join(self.project.id.to_string())
            .join(format!(
                "{name}-{short}",
                short = &session_id.to_string()[..8]
            ));
        empty_destination(&materialized)?;
        let session = Session {
            authorization: Some(crate::authorization::AssignmentAuthorization {
                scope: scope.clone(),
                revision: 1,
                active_session: Some(execution_id),
                pending_handoff: None,
                root_instance: Some(instance),
            }),
            format: FORMAT_VERSION,
            id: session_id,
            name: name.clone(),
            principal: principal.to_owned(),
            intent: intent.to_owned(),
            base_snapshot: state.head,
            base_projection_manifest: projection_digest.clone(),
            current_snapshot: state.head,
            version: 1,
            view_id,
            root: materialized.clone(),
            status: SessionStatus::Active,
            delivered_manifest: Some(projection_digest.clone()),
            undo_boundary: Some(state.head),
            policy_revision: Some(*policy.revisions.get(principal).unwrap_or(&0)),
        };
        let view = ViewRecord {
            execution_session: Some(execution_id),
            format: FORMAT_VERSION,
            id: view_id,
            project_id: self.project.id,
            kind: ViewKind::Work,
            principal: principal.to_owned(),
            root: materialized.clone(),
            work_name: Some(name.clone()),
            version: 1,
        };
        let execution = crate::authorization::ExecutionSession {
            format: 1,
            id: execution_id,
            assignment_id: session.id,
            work_name: name.clone(),
            status: crate::authorization::ExecutionStatus::Active,
            scope,
            revision: 1,
            task_revision: 1,
            policy_revision: session.policy_revision.unwrap_or(0),
            view_id,
            root: materialized.clone(),
            instance_id: instance,
            delivered_manifest: projection_digest.clone(),
            identity,
            created_at: Store::now(),
        };
        *self.store.request_data.borrow_mut() =
            Some(serde_json::json!({"session":{"id":execution.id,
            "work":execution.work_name,"directory":execution.root,"identity":execution.identity,
            "operations":execution.scope.operations}}));
        let (state_after, mut required) = self.install_metadata_operation(
            &state,
            &self.project.owner,
            "work",
            "start isolated work",
            Vec::new(),
        )?;
        required.push(projection_path);
        let locator = Locator {
            format: FORMAT_VERSION,
            project_id: self.project.id,
            view_id,
            view_version: 1,
            store_path: None,
        };
        self.store.apply_transaction(JournalPayload {
            publication: None,
            materialization: Some(crate::model::Materialization {
                namespace_protocol: Some(1),
                id: Uuid::new_v4(),
                root: materialized.clone(),
                expected: Manifest {
                    format: crate::model::MANIFEST_FORMAT_VERSION,
                    entries: Vec::new(),
                },
                desired: projected,
                ignores: policy.left_out(),
                locator: locator.clone(),
            }),
            locator_updates: vec![crate::model::LocatorUpdate {
                root: materialized.clone(),
                expected: None,
                desired: locator,
            }],
            format: FORMAT_VERSION,
            base_transaction_version: state.transaction_version,
            resulting_state: state_after,
            required_files: required,
            updates: vec![
                self.store.acknowledge_history(session.id)?,
                Store::mutable_update(format!("executions/{execution_id}.json"), &execution)?,
                Store::mutable_update("policies/current.json".into(), &policy)?,
                Store::mutable_update(format!("sessions/{name}.json"), &session)?,
                Store::mutable_update(format!("views/{view_id}.json"), &view)?,
            ],
        })?;
        Ok(WorkResult {
            name,
            path: materialized,
        })
    }
}

/// Writes `manifest` into a new empty folder (created 0700). Files get their
/// saved mode within the restore cap (`modes::install_mode`), or 0600/0700
/// when `private`.
pub(super) fn materialize_new(
    store: &Store,
    manifest: &Manifest,
    destination: &Path,
    private: bool,
) -> Result<()> {
    let destination = empty_destination(destination)?;
    for entry in &manifest.entries {
        let relative = relative_path(&entry.path);
        let (mut reader, size) = store.verified_reader(&entry.blob)?;
        if size != entry.size {
            return Err(Error::Integrity("materialization size mismatch".into()));
        }
        let temp = relative
            .parent()
            .ok_or(Error::Unavailable)?
            .join(format!(".ntv-tmp-{}", Uuid::new_v4()));
        crate::fsutil::secure_install_stream(
            &destination,
            &relative,
            &temp,
            reader.as_mut(),
            crate::fsinstall::InstallOptions {
                custody: None,
                digest: &entry.blob,
                size: Some(entry.size),
                fence: None,
                replace: crate::fsinstall::Replace::Never,
                mode: if private {
                    crate::modes::private_mode(entry)
                } else {
                    crate::modes::install_mode(entry)
                },
            },
        )?;
    }
    sync_dir(&destination)?;
    Ok(())
}
