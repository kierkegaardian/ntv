//! Prune closed subtrees before enumeration; validate candidate paths before policy.
use crate::{
    model::{Policy, RuleEffect},
    path::{normalize_relative, rule_covers},
    policy::{Access, allowed},
};
use std::path::Path;
pub(crate) struct Scope<'a> {
    pub policy: &'a Policy,
    pub owner: &'a str,
    pub principal: &'a str,
}
impl Scope<'_> {
    pub fn include(&self, relative: &Path, directory: bool) -> bool {
        if self.principal == self.owner || relative.as_os_str().is_empty() {
            return true;
        }
        let path = match normalize_relative(relative, false) {
            Ok(p) => p,
            Err(_) => {
                return relative
                    .parent()
                    .and_then(|p| normalize_relative(p, true).ok())
                    .is_some_and(|p| {
                        allowed(self.policy, self.owner, self.principal, &p, Access::Read)
                    });
            }
        };
        allowed(self.policy, self.owner, self.principal, &path, Access::Read)
            || (directory
                && self.policy.rules.iter().any(|r| {
                    r.principal == self.principal
                        && r.effect == RuleEffect::Allow
                        && r.read
                        && rule_covers(&path, &r.path)
                }))
    }
}
