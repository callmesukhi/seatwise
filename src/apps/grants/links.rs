//! Cross-check effective memberships on each direct edge, without expanding
//! all paths or trusting an IdP's nesting semantics for a particular app.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use serde::Deserialize;

use super::{Assignment, GrantId, GrantKind, Membership, Owner, grant_key, valid_id};

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(skip_serializing)]
    as_of: String,
    authority_id: String,
    child_group_id: String,
    parent_group_id: String,
}

struct Group {
    authority: String,
    id: String,
    parents: BTreeSet<GrantId>,
    children: usize,
    members: BTreeMap<String, bool>,
}

#[derive(Default)]
pub(super) struct Groups(BTreeMap<GrantId, Group>);

impl Groups {
    pub(super) fn read(
        reader: impl Read,
        stamp: &str,
        sources: &BTreeMap<GrantId, Vec<Assignment>>,
        owners: &BTreeMap<String, (String, Owner)>,
        records: &mut super::Records,
    ) -> Result<Self, &'static str> {
        let mut groups = BTreeMap::new();
        for row in super::schema::GROUP_LINKS
            .reader(reader)?
            .deserialize::<Link>()
        {
            let link = row.map_err(|_| "invalid directory group link export")?;
            records.record(&link.authority_id, &link)?;
            let authority = link.authority_id;
            if link.as_of != stamp
                || owners
                    .get(&authority.to_ascii_lowercase())
                    .is_none_or(|(id, _)| id != &authority)
                || !valid_id(&link.child_group_id)
                || !valid_id(&link.parent_group_id)
            {
                return Err("check group link date, directory and group IDs");
            }
            let child = grant_key(&authority, &link.child_group_id);
            let parent = grant_key(&authority, &link.parent_group_id);
            for (key, id) in [
                (&child, link.child_group_id),
                (&parent, link.parent_group_id),
            ] {
                let group = groups.entry(key.clone()).or_insert_with(|| Group {
                    authority: authority.clone(),
                    id: id.clone(),
                    parents: BTreeSet::new(),
                    children: 0,
                    members: BTreeMap::new(),
                });
                if group.id != id
                    || sources
                        .get(key)
                        .is_some_and(|a| a[0].grant_id != id || a[0].kind == GrantKind::Direct)
                {
                    return Err("group links require consistent group IDs, not direct assignments");
                }
            }
            let group = groups.get_mut(&child).ok_or("missing child group")?;
            if !group.parents.insert(parent.clone()) {
                return Err("duplicate directory group link");
            }
            groups
                .get_mut(&parent)
                .ok_or("missing parent group")?
                .children += 1;
        }
        if groups.is_empty()
            || groups
                .iter()
                .any(|(key, g)| g.parents.is_empty() && !sources.contains_key(key))
        {
            return Err("expected nonempty group links ending in assigned groups");
        }
        Ok(Self(groups))
    }

    pub(super) fn record(&mut self, key: &GrantId, m: &Membership) -> Result<bool, &'static str> {
        let Some(group) = self.0.get_mut(key) else {
            return Ok(false);
        };
        if group.authority != m.authority_id
            || group.id != m.grant_id
            || group
                .members
                .insert(m.user_id.clone(), m.inherited)
                .is_some()
        {
            return Err("conflicting or duplicate linked group membership");
        }
        Ok(!group.parents.is_empty())
    }

    pub(super) fn validate(mut self) -> Result<(), &'static str> {
        let mut leaves: Vec<_> = self
            .0
            .iter()
            .filter(|(_, g)| g.children == 0)
            .map(|(k, _)| k.clone())
            .collect();
        while let Some(key) = leaves.pop() {
            let group = self.0.remove(&key).ok_or("duplicate child group")?;
            if group.members.is_empty() {
                return Err("missing effective members for a linked group");
            }
            for id in group.parents {
                let parent = self.0.get_mut(&id).ok_or("missing linked parent group")?;
                if group
                    .members
                    .keys()
                    .any(|user| parent.members.get(user) != Some(&true))
                {
                    return Err("include each child member as inherited in every parent group");
                }
                parent.children -= 1;
                if parent.children == 0 {
                    leaves.push(id);
                }
            }
        }
        if !self.0.is_empty() {
            return Err("cyclic directory group links");
        }
        Ok(())
    }
}
