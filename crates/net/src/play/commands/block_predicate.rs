//! Предикат блока команд (`BlockPredicateArgument`): `имя[свойства]{nbt}` или
//! `#тег[свойства]{nbt}`. Один на `/execute if block`, `/fill … replace` и
//! `/clone … filtered`.

use super::dispatch::{Call, Outcome};
use super::item_predicate::Bad;
use super::{Context, args, snbt};
use crate::play::PlayPlan;
use chunkwake_data::world::TagSet;
use chunkwake_world::nbt::{Compound, Tag};
use serde_json::{Value, json};
use std::cell::Cell;

enum What<'a> {
    Block(String),
    Tag(&'a TagSet),
}

/// Разбирается один раз; состояние прошлой клетки помнится — в области
/// подряд идут одинаковые блоки.
pub(crate) struct BlockPredicate<'a> {
    plan: &'a PlayPlan,
    what: What<'a>,
    props: Vec<(String, String)>,
    nbt: Option<Compound>,
    last: Cell<Option<(u32, bool)>>,
}

/// Имя, свойства и NBT: `chest[facing=north]{Items:[]}`.
fn parts(spec: &str) -> Option<(&str, Option<&str>, Option<&str>)> {
    let end = spec.find(['[', '{']).unwrap_or(spec.len());
    let (name, mut rest) = spec.split_at(end);
    let mut props = None;
    if let Some(tail) = rest.strip_prefix('[') {
        let (inner, after) = tail.split_once(']')?;
        props = Some(inner);
        rest = after;
    }
    match rest {
        "" => Some((name, props, None)),
        nbt if nbt.starts_with('{') => Some((name, props, Some(nbt))),
        _ => None,
    }
}

impl<'a> BlockPredicate<'a> {
    /// [`Self::parse`] для команды: ошибка — ответ с местом в строке.
    pub(super) fn read(ctx: &Context<'a>, call: &Call<'_>, spec: &str) -> Result<Self, Outcome> {
        Self::parse(ctx.plan, spec)
            .map_err(|bad| call.syntax(call.name, &spec[bad.at..], false, bad.key, bad.with))
    }

    /// Место ошибки — там же, где у `BlockStateParser`.
    pub(crate) fn parse(plan: &'a PlayPlan, spec: &str) -> Result<Self, Bad> {
        let at = |part: &str| (part.as_ptr() as usize).saturating_sub(spec.as_ptr() as usize);
        let fail = |at: usize, key: &'static str, with: Vec<Value>| Bad { key, with, at };
        let Some((name, props, nbt)) = parts(spec) else {
            let key = "argument.block.property.unclosed";
            return Err(fail(spec.len(), key, Vec::new()));
        };
        let (what, shown) = match name.strip_prefix('#') {
            Some(tag) => {
                let tag = args::resource_name(tag);
                match plan.survival.block_tags.get(&tag) {
                    Some(set) => (What::Tag(set), format!("#{tag}")),
                    None => return Err(fail(0, "arguments.block.tag.unknown", vec![json!(tag)])),
                }
            }
            None => {
                let id = args::resource_name(name);
                if plan.survival.placement.default_state(&id).is_none() {
                    return Err(fail(0, "argument.block.id.invalid", vec![json!(id)]));
                }
                (What::Block(id.clone()), id)
            }
        };
        let mut wanted = Vec::new();
        for pair in props.into_iter().flat_map(|p| p.split(',')) {
            if pair.trim().is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let (key, value) = (key.trim(), value.trim().trim_matches('"'));
            if value.is_empty() {
                return Err(fail(
                    at(key) + key.len(),
                    "argument.block.property.novalue",
                    vec![json!(key), json!(shown)],
                ));
            }
            // У тега свойства проверяются на самом блоке: у разных они разные.
            if let What::Block(id) = &what {
                let pl = &plan.survival.placement;
                let state = pl.default_state(id).unwrap_or_default();
                if pl.prop(state, key).is_none() {
                    return Err(fail(
                        at(key),
                        "argument.block.property.unknown",
                        vec![json!(shown), json!(key)],
                    ));
                }
                if pl.with_prop(state, key, value).is_none() {
                    return Err(fail(
                        at(value),
                        "argument.block.property.invalid",
                        vec![json!(shown), json!(value), json!(key)],
                    ));
                }
            }
            wanted.push((key.to_owned(), value.to_owned()));
        }
        let nbt = match nbt.map(|text| (at(text), snbt::parse_value(text))) {
            None => None,
            Some((_, Some(Tag::Compound(c)))) => Some(c),
            Some((at, _)) => return Err(fail(at, "argument.nbt.expected.compound", Vec::new())),
        };
        Ok(Self {
            plan,
            what,
            props: wanted,
            nbt,
            last: Cell::new(None),
        })
    }

    fn state_fits(&self, state: u32) -> bool {
        if let Some((seen, fits)) = self.last.get()
            && seen == state
        {
            return fits;
        }
        let name = self.plan.state_name(state);
        let fits = match &self.what {
            What::Block(id) => id == name,
            What::Tag(set) => set.contains(name),
        } && self
            .props
            .iter()
            .all(|(k, v)| self.plan.survival.placement.prop(state, k) == Some(v));
        self.last.set(Some((state, fits)));
        fits
    }

    pub(crate) fn matches(&self, pos: [i32; 3], state: u32) -> bool {
        self.state_fits(state)
            && self.nbt.as_ref().is_none_or(|want| {
                self.plan
                    .block_nbt(pos)
                    .is_some_and(|have| crate::snbt::compare_compound(want, &Tag::Compound(have)))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn spec_splits_into_name_properties_and_nbt() {
        assert_eq!(parts("stone"), Some(("stone", None, None)));
        assert_eq!(
            parts("#logs[axis=y]"),
            Some(("#logs", Some("axis=y"), None))
        );
        assert_eq!(
            parts("chest[type=single]{Items:[{Slot:3b}]}"),
            Some(("chest", Some("type=single"), Some("{Items:[{Slot:3b}]}")))
        );
        assert_eq!(
            parts("chest{Items:[]}"),
            Some(("chest", None, Some("{Items:[]}")))
        );
        assert_eq!(parts("chest[type=single"), None);
        assert_eq!(parts("chest[type=single]x"), None);
    }
}
