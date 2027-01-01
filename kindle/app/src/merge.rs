//! What a note becomes when it was changed on both sides. See `protocol/README.md`, which
//! the iPhone app follows too.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::notes::{Content, Item, Note};

/// A note as it is or was, with something that changes with its picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    #[serde(flatten)]
    pub note: Note,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub picture: String,
}

impl Version {
    fn same(&self, other: &Self) -> bool {
        self.note.done == other.note.done
            && self.note.content == other.note.content
            && self.picture == other.picture
    }
}

pub fn merge(base: Option<&Version>, here: &Version, there: &Version) -> Version {
    let later = here.note.updated > there.note.updated;
    let mut result = there.clone();
    result.note.done = match base {
        Some(base) if here.note.done != base.note.done => here.note.done,
        None if later => here.note.done,
        _ => there.note.done,
    };
    match (&here.note.content, &there.note.content) {
        (Content::List { items: here }, Content::List { items: there }) => {
            let base = match base.map(|base| &base.note.content) {
                Some(Content::List { items }) => items.as_slice(),
                _ => &[],
            };
            result.note.content = Content::List { items: merge_items(base, here, there) };
        }
        _ => {
            let same = |a: &Version, b: &Version| {
                a.note.content == b.note.content && a.picture == b.picture
            };
            let changed_here = base.is_none_or(|base| !same(base, here));
            let changed_there = base.is_none_or(|base| !same(base, there));
            if changed_here && (later || !changed_there) {
                result.note.content = here.note.content.clone();
                result.picture = here.picture.clone();
            }
        }
    }
    if !result.same(there) {
        result.note.updated = here.note.updated.max(there.note.updated) + 1;
    }
    result
}

/// The text, and how many items before it have the same.
type Key<'a> = (&'a str, usize);

fn keys(items: &[Item]) -> Vec<(Key<'_>, bool)> {
    let mut seen = HashMap::new();
    items
        .iter()
        .map(|item| {
            let count = seen.entry(item.text.as_str()).or_insert(0);
            *count += 1;
            ((item.text.as_str(), *count), item.done)
        })
        .collect()
}

fn merge_items(base: &[Item], here: &[Item], there: &[Item]) -> Vec<Item> {
    let here_in_order = keys(here);
    let base: HashMap<_, _> = keys(base).into_iter().collect();
    let here: HashMap<_, _> = here_in_order.iter().copied().collect();
    let there = keys(there);
    let item = |(text, _): Key, done| Item { text: text.to_owned(), done };
    let mut result = Vec::new();
    for &(key, done) in &there {
        match (base.get(&key), here.get(&key)) {
            // Removed here.
            (Some(_), None) => {}
            (Some(&before), Some(&now)) if now != before => result.push(item(key, now)),
            (None, Some(&now)) => result.push(item(key, now || done)),
            _ => result.push(item(key, done)),
        }
    }
    for (key, done) in here_in_order {
        if !base.contains_key(&key) && !there.iter().any(|(other, _)| *other == key) {
            result.push(item(key, done));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_as_agreed() {
        let vectors: serde_json::Value =
            serde_json::from_str(include_str!("../../../protocol/vectors.json")).unwrap();
        let version = |value: &serde_json::Value| -> Option<Version> {
            let mut value = value.clone();
            value.as_object_mut()?.extend([("id".into(), "1".into()), ("created".into(), 1.into())]);
            Some(serde_json::from_value(value).unwrap())
        };
        let cases = vectors["merge"].as_array().unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let [base, here, there, result] =
                ["base", "local", "remote", "result"].map(|name| version(&case[name]));
            let merged = merge(base.as_ref(), &here.unwrap(), &there.unwrap());
            assert_eq!(merged, result.unwrap(), "{}", case["name"]);
        }
    }
}
