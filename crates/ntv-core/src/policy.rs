use std::collections::BTreeMap;

use crate::model::{Manifest, Policy, RuleEffect};
use crate::path::rule_covers;

#[derive(Debug, Clone, Copy)]
pub enum Access {
    Read,
    Write,
}

/// Whether one of `rules` covers `path`.
pub(crate) fn covered(rules: &[String], path: &str) -> bool {
    rules.iter().any(|rule| rule_covers(rule, path))
}

impl Policy {
    /// What saves leave out by a rule: ignored and private paths.
    pub(crate) fn left_out(&self) -> Vec<String> {
        self.ignores.iter().chain(&self.private).cloned().collect()
    }

    /// Replaces the ignore list, and forgets what is said about rules that
    /// are not in it any more.
    pub(crate) fn set_ignores(&mut self, ignores: Vec<String>) {
        self.ignores = ignores;
        let Self {
            ignores, stopped, ..
        } = self;
        stopped.retain(|rule| ignores.contains(rule));
    }

    /// Whether `path` is no part of the project any more, although an earlier
    /// save or an agent's work may have it.
    pub(crate) fn dropped(&self, path: &str) -> bool {
        covered(&self.private, path) || covered(&self.stopped, path)
    }

    pub(crate) fn without_dropped(&self, mut files: Manifest) -> Manifest {
        files.entries.retain(|e| !self.dropped(&e.path));
        files
    }
}

pub fn allowed(policy: &Policy, owner: &str, principal: &str, path: &str, access: Access) -> bool {
    if principal == owner {
        return true;
    }
    // Also in earlier saves, from before it was private.
    if covered(&policy.private, path) {
        return false;
    }
    let mut decision: Option<(usize, bool)> = None;
    for rule in &policy.rules {
        if rule.principal != principal || !rule_covers(&rule.path, path) {
            continue;
        }
        let applies = match access {
            Access::Read => rule.read,
            Access::Write => rule.write,
        };
        if !applies {
            continue;
        }
        let specificity = rule.path.split('/').filter(|part| !part.is_empty()).count();
        let allow = rule.effect == RuleEffect::Allow;
        match decision {
            None => decision = Some((specificity, allow)),
            Some((current, _)) if specificity > current => {
                decision = Some((specificity, allow));
            }
            Some((current, true)) if specificity == current && !allow => {
                decision = Some((specificity, false));
            }
            _ => {}
        }
    }
    decision.is_some_and(|(_, allow)| allow)
}

pub fn project(manifest: &Manifest, policy: &Policy, owner: &str, principal: &str) -> Manifest {
    Manifest {
        format: manifest.format,
        entries: manifest
            .entries
            .iter()
            .filter(|entry| allowed(policy, owner, principal, &entry.path, Access::Read))
            .cloned()
            .collect(),
    }
}

/// Path -> (blob, size, executable, mode).
pub type EntryMeta = (String, u64, Option<bool>, Option<u32>);

pub fn entry_map(manifest: &Manifest) -> BTreeMap<String, EntryMeta> {
    manifest
        .entries
        .iter()
        .map(|entry| {
            (
                entry.path.clone(),
                (entry.blob.clone(), entry.size, entry.executable, entry.mode),
            )
        })
        .collect()
}

/// The delivered projection records actual conservative materialization modes,
/// including legacy files whose historical executable metadata is unknown.
pub fn delivered_project(
    manifest: &Manifest,
    policy: &Policy,
    owner: &str,
    principal: &str,
) -> Manifest {
    let mut result = project(manifest, policy, owner, principal);
    result.format = crate::model::MANIFEST_FORMAT_VERSION;
    for entry in &mut result.entries {
        entry.executable = Some(entry.executable.unwrap_or(false));
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::model::{FORMAT_VERSION, Policy, Principal, PrincipalKind, Rule};

    use super::*;

    #[test]
    fn default_deny_and_specific_deny_win() {
        let mut principals = BTreeMap::new();
        principals.insert(
            "agent".into(),
            Principal {
                name: "agent".into(),
                kind: PrincipalKind::Agent,
            },
        );
        let policy = Policy {
            capabilities: BTreeMap::new(),
            revisions: BTreeMap::new(),
            ignores: Vec::new(),
            stopped: Vec::new(),
            private: Vec::new(),
            not_private: Vec::new(),
            format: FORMAT_VERSION,
            principals,
            rules: vec![
                Rule {
                    principal: "agent".into(),
                    path: "src".into(),
                    effect: RuleEffect::Allow,
                    read: true,
                    write: true,
                },
                Rule {
                    principal: "agent".into(),
                    path: "src/private".into(),
                    effect: RuleEffect::Deny,
                    read: true,
                    write: true,
                },
            ],
        };
        assert!(allowed(
            &policy,
            "owner",
            "agent",
            "src/main.rs",
            Access::Read
        ));
        assert!(!allowed(
            &policy,
            "owner",
            "agent",
            "src/private/key",
            Access::Read
        ));
        assert!(!allowed(&policy, "owner", "agent", "README", Access::Read));
        assert!(allowed(
            &policy,
            "owner",
            "owner",
            "anything",
            Access::Write
        ));
    }

    #[test]
    fn equal_specificity_deny_wins_and_write_only_cannot_read() {
        let mut principals = BTreeMap::new();
        principals.insert(
            "agent".into(),
            Principal {
                name: "agent".into(),
                kind: PrincipalKind::Agent,
            },
        );
        let policy = Policy {
            capabilities: BTreeMap::new(),
            revisions: BTreeMap::new(),
            ignores: Vec::new(),
            stopped: Vec::new(),
            private: Vec::new(),
            not_private: Vec::new(),
            format: FORMAT_VERSION,
            principals,
            rules: vec![
                Rule {
                    principal: "agent".into(),
                    path: "scope".into(),
                    effect: RuleEffect::Allow,
                    read: true,
                    write: true,
                },
                Rule {
                    principal: "agent".into(),
                    path: "scope".into(),
                    effect: RuleEffect::Deny,
                    read: true,
                    write: false,
                },
                Rule {
                    principal: "agent".into(),
                    path: "dropbox".into(),
                    effect: RuleEffect::Allow,
                    read: false,
                    write: true,
                },
            ],
        };
        assert!(!allowed(
            &policy,
            "owner",
            "agent",
            "scope/file",
            Access::Read
        ));
        assert!(allowed(
            &policy,
            "owner",
            "agent",
            "scope/file",
            Access::Write
        ));
        assert!(!allowed(
            &policy,
            "owner",
            "agent",
            "dropbox/new",
            Access::Read
        ));
        assert!(allowed(
            &policy,
            "owner",
            "agent",
            "dropbox/new",
            Access::Write
        ));
    }
}
