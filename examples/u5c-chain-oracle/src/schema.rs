//! The locations of a transaction that the Dijkstra CDDL defines.

use std::collections::BTreeSet;

use cddl::ast::{CDDL, Group, GroupEntry, MemberKey, Rule, Type, Type2};
use cddl::token::Value;

use crate::coverage::Location;

/// Every transaction body key, auxiliary data map key, certificate tag and redeemer tag that the CDDL text defines.
pub fn locations(text: &str) -> BTreeSet<Location> {
    let doc = cddl::parser::cddl_from_str(text, false).expect("the CDDL parses");
    let mut out = BTreeSet::new();
    let body = map_keys(&doc, "transaction_body");
    let aux = map_keys(&doc, "auxiliary_data_map");
    let certs = choice_names(&doc, "certificate");
    let tags = uints(&doc, "redeemer_tag");
    out.extend(body.into_iter().map(Location::Body));
    out.extend(aux.into_iter().map(Location::AuxData));
    out.extend(certs.iter().map(|n| Location::CertTag(group_tag(&doc, n))));
    out.extend(tags.into_iter().map(Location::RedeemerTag));
    out
}

/// The type choices of every type rule named `name`.
fn type_choices<'a>(doc: &'a CDDL<'a>, name: &str) -> Vec<&'a Type2<'a>> {
    let found: Vec<_> = doc
        .rules
        .iter()
        .filter_map(|r| match r {
            Rule::Type { rule, .. } if rule.name.ident == name => Some(&rule.value),
            _ => None,
        })
        .flat_map(|t: &Type| t.type_choices.iter().map(|c| &c.type1.type2))
        .collect();
    assert!(!found.is_empty(), "the CDDL defines no type rule {name}");
    found
}

/// The group of a map or array type, inside any tag.
fn group<'a>(t: &'a Type2<'a>, name: &str) -> &'a Group<'a> {
    match t {
        Type2::Map { group, .. } | Type2::Array { group, .. } => group,
        Type2::TaggedData { t, .. } if t.type_choices.len() == 1 => {
            group(&t.type_choices[0].type1.type2, name)
        }
        other => panic!("{name} is not a map or an array: {other}"),
    }
}

/// The entries of every choice of a group.
fn entries<'a>(g: &'a Group<'a>) -> impl Iterator<Item = &'a GroupEntry<'a>> {
    g.group_choices
        .iter()
        .flat_map(|c| c.group_entries.iter().map(|(e, _)| e))
}

/// The uint keys of the map rule `name`, which holds no other entry.
fn map_keys(doc: &CDDL, name: &str) -> Vec<u64> {
    let mut keys = vec![];
    for t in type_choices(doc, name) {
        for e in entries(group(t, name)) {
            let key = match e {
                GroupEntry::ValueMemberKey { ge, .. } => match &ge.member_key {
                    Some(MemberKey::Value {
                        value: Value::UINT(k),
                        ..
                    }) => Some(*k as u64),
                    Some(MemberKey::Type1 { t1, .. }) => match t1.type2 {
                        Type2::UintValue { value, .. } => Some(value as u64),
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            keys.push(
                key.unwrap_or_else(|| panic!("{name} holds an entry without a uint key: {e}")),
            );
        }
    }
    assert!(!keys.is_empty(), "{name} holds no key");
    keys
}

/// The rule names that the array rule `name` offers as its group choices.
fn choice_names<'a>(doc: &'a CDDL<'a>, name: &str) -> Vec<&'a str> {
    let mut names = vec![];
    for t in type_choices(doc, name) {
        for e in entries(group(t, name)) {
            let choice = match e {
                GroupEntry::TypeGroupname { ge, .. } => Some(ge.name.ident),
                GroupEntry::ValueMemberKey { ge, .. } if ge.member_key.is_none() => {
                    match &ge.entry_type.type_choices[..] {
                        [c] => match &c.type1.type2 {
                            Type2::Typename { ident, .. } => Some(ident.ident),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            };
            names.push(
                choice.unwrap_or_else(|| {
                    panic!("{name} offers a choice that is not a rule name: {e}")
                }),
            );
        }
    }
    assert!(!names.is_empty(), "{name} offers no choice");
    names
}

/// The uint that the group rule `name` opens with.
fn group_tag(doc: &CDDL, name: &str) -> u64 {
    let entry = doc
        .rules
        .iter()
        .find_map(|r| match r {
            Rule::Group { rule, .. } if rule.name.ident == name => Some(&rule.entry),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the CDDL defines no group rule {name}"));
    let first = match entry {
        GroupEntry::InlineGroup { group, .. } => entries(group).next(),
        other => Some(other),
    };
    match first {
        Some(GroupEntry::ValueMemberKey { ge, .. }) if ge.member_key.is_none() => {
            match &ge.entry_type.type_choices[..] {
                [c] => match c.type1.type2 {
                    Type2::UintValue { value, .. } => Some(value as u64),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
    .unwrap_or_else(|| panic!("{name} does not open with a uint"))
}

/// The uints that the type rule `name` offers as its choices, which are all uints.
fn uints(doc: &CDDL, name: &str) -> Vec<u64> {
    type_choices(doc, name)
        .into_iter()
        .map(|t| match t {
            Type2::UintValue { value, .. } => *value as u64,
            other => panic!("{name} offers a choice that is not a uint: {other}"),
        })
        .collect()
}
