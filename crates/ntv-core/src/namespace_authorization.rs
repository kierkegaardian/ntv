use crate::model::{Manifest, Policy};
use crate::path::rule_covers;
use crate::policy::{Access, allowed};
use crate::{Error, Result};

/// Namespace authority must not depend on whether an unreadable entry exists.
pub(crate) fn require_change(
    policy: &Policy,
    owner: &str,
    principal: &str,
    delivered: &Manifest,
    path: &str,
    creates: bool,
) -> Result<()> {
    let writable = |p: &str| {
        allowed(policy, owner, principal, p, Access::Read)
            && allowed(policy, owner, principal, p, Access::Write)
    };
    if !writable(path) {
        return Err(Error::Unavailable);
    }
    let key = path.to_lowercase();
    for rule in policy.rules.iter().filter(|r| r.principal == principal) {
        let boundary = rule.path.to_lowercase();
        if (rule_covers(&key, &boundary) || rule_covers(&boundary, &key)) && !writable(&rule.path) {
            // A readonly ancestor may delegate a writable subtree. Only a
            // descendant/alias boundary can obstruct this particular entry.
            if rule_covers(&key, &boundary) || !rule_covers(&rule.path, path) {
                return Err(Error::Unavailable);
            }
        }
    }
    if creates {
        let mut prefix = String::new();
        for component in path.split('/') {
            let parent = prefix.clone();
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            if !delivered
                .entries
                .iter()
                .any(|e| rule_covers(&prefix, &e.path))
                && !writable(&parent)
            {
                return Err(Error::Unavailable);
            }
        }
    }
    Ok(())
}
