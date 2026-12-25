use std::collections::BTreeSet;
use std::path::Path;

use crate::authorization::{ScopeRule, TaskScope, default_capabilities};
use crate::model::{Policy, RuleEffect};
use crate::path::{normalize_relative, rule_covers};
use crate::policy::Access;
use crate::{Error, Result};

impl TaskScope {
    pub fn from_policy(policy: &Policy, principal: &str) -> Self {
        Self {
            format: 1,
            rules: policy
                .rules
                .iter()
                .filter(|r| r.principal == principal)
                .map(|r| ScopeRule {
                    path: r.path.clone(),
                    effect: r.effect.clone(),
                    read: r.read,
                    write: r.write,
                })
                .collect(),
            operations: default_capabilities(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.format != 1 {
            return Err(Error::InvalidScope);
        }
        for rule in &self.rules {
            if normalize_relative(Path::new(&rule.path), true)? != rule.path
                || (!rule.read && !rule.write)
            {
                return Err(Error::InvalidScope);
            }
        }
        Ok(())
    }

    pub fn allows(&self, path: &str, access: Access) -> bool {
        let mut decision = None;
        for r in &self.rules {
            if !rule_covers(&r.path, path)
                || !match access {
                    Access::Read => r.read,
                    Access::Write => r.write,
                }
            {
                continue;
            }
            let depth = r.path.split('/').filter(|p| !p.is_empty()).count();
            let allow = r.effect == RuleEffect::Allow;
            match decision {
                None => decision = Some((depth, allow)),
                Some((d, _)) if depth > d => decision = Some((depth, allow)),
                Some((d, true)) if depth == d && !allow => decision = Some((depth, false)),
                _ => {}
            }
        }
        decision.is_some_and(|(_, allow)| allow)
    }

    /// Decisions are constant between rule boundaries. Checking every boundary
    /// from both rule tries proves containment for future paths as well as files.
    pub fn require_subset(&self, ceiling: &Self) -> Result<()> {
        self.validate()?;
        ceiling.validate()?;
        if !self.operations.is_subset(&ceiling.operations) {
            return Err(Error::ScopeExpansion);
        }
        let boundaries: BTreeSet<_> = self
            .rules
            .iter()
            .chain(&ceiling.rules)
            .map(|r| r.path.as_str())
            .chain(std::iter::once(""))
            .collect();
        for path in boundaries {
            for access in [Access::Read, Access::Write] {
                if self.allows(path, access) && !ceiling.allows(path, access) {
                    return Err(Error::ScopeExpansion);
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn intersect_policy(
    policy: &Policy,
    principal: &str,
    task: &TaskScope,
    session: Option<&TaskScope>,
) -> Policy {
    let project = TaskScope::from_policy(policy, principal);
    let boundaries: BTreeSet<_> = project
        .rules
        .iter()
        .chain(&task.rules)
        .chain(session.into_iter().flat_map(|s| s.rules.iter()))
        .map(|r| r.path.clone())
        .collect();
    let mut result = policy.clone();
    result.rules.retain(|r| r.principal != principal);
    for path in boundaries {
        for access in [Access::Read, Access::Write] {
            let allow = project.allows(&path, access)
                && task.allows(&path, access)
                && session.is_none_or(|s| s.allows(&path, access));
            result.rules.push(crate::model::Rule {
                principal: principal.into(),
                path: path.clone(),
                effect: if allow {
                    RuleEffect::Allow
                } else {
                    RuleEffect::Deny
                },
                read: matches!(access, Access::Read),
                write: matches!(access, Access::Write),
            });
        }
    }
    result
}

impl TaskScope {
    pub(crate) fn intersection(&self, other: &Self) -> Self {
        let boundaries: BTreeSet<_> = self
            .rules
            .iter()
            .chain(&other.rules)
            .map(|r| r.path.clone())
            .collect();
        let mut rules = Vec::new();
        for path in boundaries {
            for access in [Access::Read, Access::Write] {
                let allow = self.allows(&path, access) && other.allows(&path, access);
                rules.push(ScopeRule {
                    path: path.clone(),
                    effect: if allow {
                        RuleEffect::Allow
                    } else {
                        RuleEffect::Deny
                    },
                    read: matches!(access, Access::Read),
                    write: matches!(access, Access::Write),
                });
            }
        }
        Self {
            format: 1,
            rules,
            operations: self
                .operations
                .intersection(&other.operations)
                .copied()
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope(rules: &[(&str, RuleEffect)]) -> TaskScope {
        TaskScope {
            format: 1,
            operations: default_capabilities(),
            rules: rules
                .iter()
                .map(|(p, e)| ScopeRule {
                    path: (*p).into(),
                    effect: e.clone(),
                    read: true,
                    write: true,
                })
                .collect(),
        }
    }
    #[test]
    fn subset_checks_future_denied_descendants_and_specific_overrides() {
        use RuleEffect::{Allow, Deny};
        let parent = scope(&[("src", Allow), ("src/private", Deny)]);
        assert!(
            scope(&[("src/parser", Allow)])
                .require_subset(&parent)
                .is_ok()
        );
        assert!(scope(&[("src", Allow)]).require_subset(&parent).is_err());
        assert!(
            scope(&[
                ("src", Allow),
                ("src/private", Deny),
                ("src/private/new", Allow)
            ])
            .require_subset(&parent)
            .is_err()
        );
        assert!(scope(&[("src2", Allow)]).require_subset(&parent).is_err());
    }
    #[test]
    fn capabilities_and_equal_specificity_denies_are_boundaries() {
        use RuleEffect::{Allow, Deny};
        let parent = scope(&[("", Allow), ("secrets", Deny)]);
        assert!(
            scope(&[("secrets", Allow), ("secrets", Deny)])
                .require_subset(&parent)
                .is_ok()
        );
        let mut child = scope(&[("src", Allow)]);
        child
            .operations
            .insert(crate::authorization::Capability::ExportGit);
        assert!(child.require_subset(&parent).is_err());
        child.rules[0].path = "src/../secrets".into();
        assert!(child.validate().is_err());
    }
}
