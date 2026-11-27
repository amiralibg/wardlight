//! Merging an incoming vault (a backup or an import) into the current one.
//!
//! Items are matched by id. For an item present on both sides with different
//! contents, the newer `updated_at` wins; every such pair is reported as a
//! conflict so the user can see what was decided. Nothing is ever deleted by
//! a merge. When an entry's password loses, it's kept in password history.

use uuid::Uuid;

use crate::model::{Entry, SshHost, SshKey, Vault};
use crate::time::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Entry,
    SshKey,
    SshHost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Local,
    Incoming,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ItemKind,
    pub id: Uuid,
    pub title: String,
    pub local_updated: Millis,
    pub incoming_updated: Millis,
    pub winner: Side,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub new: usize,
    pub changed: usize,
    pub identical: usize,
}

/// What a merge will do (or did). Counts are per item kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergePlan {
    pub entries: Tally,
    pub ssh_keys: Tally,
    pub ssh_hosts: Tally,
    pub conflicts: Vec<Conflict>,
}

impl MergePlan {
    pub fn total(&self) -> Tally {
        let t = [self.entries, self.ssh_keys, self.ssh_hosts];
        Tally {
            new: t.iter().map(|t| t.new).sum(),
            changed: t.iter().map(|t| t.changed).sum(),
            identical: t.iter().map(|t| t.identical).sum(),
        }
    }
}

trait Item: Clone {
    const KIND: ItemKind;
    fn id(&self) -> Uuid;
    fn updated(&self) -> Millis;
    fn label(&self) -> String;
    fn same(&self, o: &Self) -> bool;
    /// Called when `loser` is replaced by `self`.
    fn absorb(&mut self, _loser: &Self) {}
}

impl Item for Entry {
    const KIND: ItemKind = ItemKind::Entry;
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated(&self) -> Millis {
        self.updated_at
    }
    fn label(&self) -> String {
        self.title.clone()
    }
    fn same(&self, o: &Self) -> bool {
        self.same_content(o)
    }
    fn absorb(&mut self, loser: &Self) {
        if !loser.password.is_empty() {
            self.remember(loser.password.clone(), loser.updated_at);
        }
        for h in &loser.history {
            self.remember(h.password.clone(), h.changed_at);
        }
        self.created_at = self.created_at.min(loser.created_at);
    }
}

impl Item for SshKey {
    const KIND: ItemKind = ItemKind::SshKey;
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated(&self) -> Millis {
        self.updated_at
    }
    fn label(&self) -> String {
        self.name.clone()
    }
    fn same(&self, o: &Self) -> bool {
        self.same_content(o)
    }
}

impl Item for SshHost {
    const KIND: ItemKind = ItemKind::SshHost;
    fn id(&self) -> Uuid {
        self.id
    }
    fn updated(&self) -> Millis {
        self.updated_at
    }
    fn label(&self) -> String {
        self.alias.clone()
    }
    fn same(&self, o: &Self) -> bool {
        self.same_content(o)
    }
}

fn merge_items<T: Item>(local: &mut Vec<T>, incoming: &[T], apply: bool, conflicts: &mut Vec<Conflict>) -> Tally {
    let mut tally = Tally::default();
    for inc in incoming {
        match local.iter().position(|l| l.id() == inc.id()) {
            None => {
                tally.new += 1;
                if apply {
                    local.push(inc.clone());
                }
            }
            Some(i) if local[i].same(inc) => tally.identical += 1,
            Some(i) => {
                tally.changed += 1;
                let winner = if inc.updated() > local[i].updated() { Side::Incoming } else { Side::Local };
                conflicts.push(Conflict {
                    kind: T::KIND,
                    id: inc.id(),
                    title: local[i].label(),
                    local_updated: local[i].updated(),
                    incoming_updated: inc.updated(),
                    winner,
                });
                if apply {
                    if winner == Side::Incoming {
                        let mut w = inc.clone();
                        w.absorb(&local[i]);
                        local[i] = w;
                    } else {
                        local[i].absorb(inc);
                    }
                }
            }
        }
    }
    tally
}

fn run(local: &mut Vault, incoming: &Vault, apply: bool) -> MergePlan {
    let mut plan = MergePlan::default();
    plan.entries = merge_items(&mut local.entries, &incoming.entries, apply, &mut plan.conflicts);
    plan.ssh_keys = merge_items(&mut local.ssh_keys, &incoming.ssh_keys, apply, &mut plan.conflicts);
    plan.ssh_hosts = merge_items(&mut local.ssh_hosts, &incoming.ssh_hosts, apply, &mut plan.conflicts);
    if apply {
        for f in &incoming.folders {
            if !local.folders.contains(f) {
                local.folders.push(f.clone());
            }
        }
    }
    plan
}

/// What merging `incoming` into `local` would do, without changing anything.
pub fn preview(local: &Vault, incoming: &Vault) -> MergePlan {
    let mut scratch = local.clone();
    run(&mut scratch, incoming, false)
}

/// Merges `incoming` into `local` (newest `updated_at` wins) and returns what happened.
pub fn merge(local: &mut Vault, incoming: &Vault) -> MergePlan {
    run(local, incoming, true)
}

/// For imports from other apps (no shared ids): gives each incoming entry the
/// id of a local entry with the same title, username and domain, so merge
/// treats them as the same login. Browsers title logins by domain, so when
/// no title matches, a single local entry with the same username and domain
/// counts too.
pub fn align_by_identity(local: &Vault, incoming: &mut [Entry]) {
    let key = |e: &Entry| (e.title.trim().to_lowercase(), e.username.trim().to_lowercase(), e.domain().to_lowercase());
    let site = |e: &Entry| (e.username.trim().to_lowercase(), e.domain().to_lowercase());
    for inc in incoming {
        let k = key(inc);
        if let Some(l) = local.entries.iter().find(|l| key(l) == k) {
            inc.id = l.id;
            continue;
        }
        let s = site(inc);
        if s.1.is_empty() {
            continue;
        }
        let mut same_site = local.entries.iter().filter(|l| site(l) == s);
        if let (Some(l), None) = (same_site.next(), same_site.next()) {
            inc.id = l.id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(title: &str, pw: &str, updated: Millis) -> Entry {
        let mut e = Entry::new(title);
        e.password = pw.into();
        e.created_at = 1;
        e.updated_at = updated;
        e
    }

    #[test]
    fn new_changed_identical_and_newest_wins() {
        let a = entry("A", "a1", 100);
        let b = entry("B", "b1", 100);
        let c = entry("C", "c1", 300);
        let mut local = Vault { entries: vec![a.clone(), b.clone(), c.clone()], ..Vault::default() };

        let mut b2 = b.clone();
        b2.password = "b2".into();
        b2.updated_at = 200; // incoming newer: wins
        let mut c2 = c.clone();
        c2.password = "c0".into();
        c2.updated_at = 250; // incoming older: local kept
        let d = entry("D", "d1", 50);
        let incoming = Vault { entries: vec![a.clone(), b2, c2, d], folders: vec!["Imported".into()], ..Vault::default() };

        let plan = preview(&local, &incoming);
        assert_eq!(plan.entries, Tally { new: 1, changed: 2, identical: 1 });
        assert_eq!(local.entries.len(), 3, "preview must not modify");

        let done = merge(&mut local, &incoming);
        assert_eq!(done, plan);
        assert_eq!(local.entries.len(), 4);
        assert_eq!(local.entry(b.id).unwrap().password.expose(), "b2");
        assert_eq!(local.entry(c.id).unwrap().password.expose(), "c1");
        let winners: Vec<Side> = done.conflicts.iter().map(|c| c.winner).collect();
        assert_eq!(winners, [Side::Incoming, Side::Local]);
        // Losing passwords are kept in history on both paths.
        assert_eq!(local.entry(b.id).unwrap().history[0].password.expose(), "b1");
        assert_eq!(local.entry(c.id).unwrap().history[0].password.expose(), "c0");
        assert_eq!(local.folders, ["Imported"]);

        // Merging the same thing again changes nothing new.
        let again = merge(&mut local, &incoming);
        assert_eq!(again.entries.new, 0);
    }

    #[test]
    fn align_matches_imported_logins() {
        let mut l = entry("GitHub", "x", 10);
        l.username = "me@example.com".into();
        l.url = "https://github.com".into();
        let local = Vault { entries: vec![l.clone()], ..Vault::default() };
        let mut inc = entry("github ", "y", 20);
        inc.username = "ME@example.com".into();
        inc.url = "https://www.github.com/login".into();
        let mut v = vec![inc];
        align_by_identity(&local, &mut v);
        assert_eq!(v[0].id, l.id);
    }

    #[test]
    fn align_browser_logins_by_username_and_domain() {
        let mut l = entry("GitHub", "x", 10);
        l.username = "octo".into();
        l.url = "https://github.com".into();
        let mut work = entry("GitHub (work)", "z", 10);
        work.username = "octo-work".into();
        work.url = "https://github.com".into();
        let local = Vault { entries: vec![l.clone(), work.clone()], ..Vault::default() };
        // A browser export titles it by domain.
        let mut inc = entry("github.com", "y", 20);
        inc.username = "octo".into();
        inc.url = "https://github.com/session".into();
        let mut other = entry("github.com", "w", 20);
        other.username = "someone-else".into();
        other.url = "https://github.com".into();
        let mut v = vec![inc, other.clone()];
        align_by_identity(&local, &mut v);
        assert_eq!(v[0].id, l.id);
        assert_eq!(v[1].id, other.id, "a different username stays a new login");
        // Two local entries for the same user and site: ambiguous, don't guess.
        let mut dup = l.clone();
        dup.id = uuid::Uuid::new_v4();
        dup.title = "GitHub again".into();
        let local2 = Vault { entries: vec![l.clone(), dup], ..Vault::default() };
        let mut v2 = vec![v[0].clone()];
        v2[0].id = uuid::Uuid::new_v4();
        let before = v2[0].id;
        align_by_identity(&local2, &mut v2);
        assert_eq!(v2[0].id, before);
    }
}
