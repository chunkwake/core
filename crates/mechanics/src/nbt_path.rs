//! Путь NBT команд и текста (`NbtPathArgument.NbtPath`): `Foo.Bar[0]`,
//! `Items[{Slot:0b}].id`, `{Foo:1b}`.
//!
//! Путь — это цепочка узлов, и каждый отдаёт сколько угодно тегов: `[]` — все
//! элементы списка, `[{…}]` — подходящие под образец. Запись, вставка и
//! удаление считают изменённые места, ноль ваниль называет «ничего не
//! изменилось».

use crate::snbt;
use chunkwake_world::nbt::{Compound, Tag};
use std::borrow::Cow;

/// `NbtPath.isTooDeep`: глубже теги команда не пишет.
const MAX_DEPTH: usize = 512;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// `CompoundChildNode`: ключ компаунда.
    Child(String),
    /// `IndexedElementNode`: элемент по номеру, отрицательный — с конца.
    Index(i32),
    /// `AllElementsNode`: `[]`.
    All,
    /// `MatchElementNode`: `[{…}]`.
    Element(Compound),
    /// `MatchObjectNode`: `ключ{…}`.
    Object(String, Compound),
    /// `MatchRootObjectNode`: `{…}` в начале пути.
    Root(Compound),
}

/// Разобранный путь вместе со своей записью: она нужна ответам команд.
#[derive(Clone, Debug, PartialEq)]
pub struct NbtPath {
    text: String,
    /// Узел и длина записи до его конца.
    nodes: Vec<(Node, usize)>,
}

/// Почему путь не разобрался. `at` — байтовое смещение в строке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathSyntax {
    pub key: &'static str,
    /// Аргумент перевода (`Expected '.'`).
    pub with: Option<&'static str>,
    pub at: usize,
}

/// Почему команда не прочла или не записала путь.
#[derive(Clone, Debug, PartialEq)]
pub enum PathError {
    /// `arguments.nbtpath.nothing_found`: начало пути до пустого узла.
    NothingFound(String),
    /// `arguments.nbtpath.too_deep`.
    TooDeep,
    /// `commands.data.modify.expected_list`.
    ExpectedList(Tag),
    /// `commands.data.modify.expected_object`.
    ExpectedObject(Tag),
    /// `commands.data.modify.invalid_index`.
    InvalidIndex(i32),
}

/// Место записи: тег дерева или число из типизированного массива. У массива
/// нет тегов-элементов, поэтому дальше такого числа путь не идёт.
enum Slot<'a> {
    Tree(&'a mut Tag),
    Number(Tag),
}

impl NbtPath {
    /// Путь целиком: хвост после него — ошибка.
    pub fn parse(text: &str) -> Result<Self, PathSyntax> {
        let (path, used) = Self::read(text)?;
        if used == text.len() {
            Ok(path)
        } else {
            Err(PathSyntax {
                key: "command.unknown.argument",
                with: None,
                at: used,
            })
        }
    }

    /// `NbtPathArgument.parse`: путь до пробела вне образцов и длина записи.
    pub fn read(text: &str) -> Result<(Self, usize), PathSyntax> {
        let mut nodes = Vec::new();
        let mut at = 0;
        while let Some(c) = peek(text, at) {
            if c == ' ' {
                break;
            }
            let node = read_node(text, &mut at, nodes.is_empty())?;
            nodes.push((node, at));
            if let Some(next) = peek(text, at)
                && !matches!(next, ' ' | '[' | '{')
            {
                expect(text, &mut at, '.')?;
            }
        }
        let path = Self {
            text: text[..at].to_owned(),
            nodes,
        };
        Ok((path, at))
    }

    /// Запись пути, как её ввели (`NbtPath.asString`).
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Все теги по пути; ни одного — ошибка с началом пути до пустого узла.
    pub fn get<'a>(&self, root: &'a Tag) -> Result<Vec<Cow<'a, Tag>>, PathError> {
        let mut found = vec![Cow::Borrowed(root)];
        for (node, end) in &self.nodes {
            found = step(node, found);
            if found.is_empty() {
                return Err(self.nothing(*end));
            }
        }
        Ok(found)
    }

    /// Сколько тегов нашёл путь (`countMatching`).
    pub fn count(&self, root: &Tag) -> usize {
        self.get(root).map_or(0, |found| found.len())
    }

    /// Первый тег по пути.
    pub fn first(&self, root: &Tag) -> Option<Tag> {
        let found = self.get(root).ok()?;
        found.into_iter().next().map(Cow::into_owned)
    }

    /// `NbtPath.set`: недостающие родители создаются. Число изменённых мест.
    pub fn set(&self, root: &mut Tag, value: &Tag) -> Result<usize, PathError> {
        if too_deep(value, self.nodes.len()) {
            return Err(PathError::TooDeep);
        }
        let Some((last, _)) = self.nodes.last() else {
            return Ok(0);
        };
        let parents = self.parents(root)?;
        Ok(trees(parents).map(|tag| set_in(last, tag, value)).sum())
    }

    /// `NbtPath.insert`: `index` меньше нуля считается от конца, `-1` — в конец.
    pub fn insert(&self, root: &mut Tag, index: i32, values: &[Tag]) -> Result<usize, PathError> {
        if values.iter().any(|tag| too_deep(tag, self.nodes.len())) {
            return Err(PathError::TooDeep);
        }
        let mut changed = 0;
        for slot in self.get_or_create(root, &Tag::List(Vec::new()))? {
            let target = match slot {
                Slot::Tree(tag) => tag,
                Slot::Number(tag) => return Err(PathError::ExpectedList(tag)),
            };
            let Some(size) = len(target) else {
                return Err(PathError::ExpectedList(target.clone()));
            };
            let mut at = if index < 0 {
                size as i32 + index + 1
            } else {
                index
            };
            let mut modified = false;
            for value in values {
                match add(target, at, value) {
                    Some(true) => {
                        at += 1;
                        modified = true;
                    }
                    Some(false) => {}
                    None => return Err(PathError::InvalidIndex(at)),
                }
            }
            changed += usize::from(modified);
        }
        Ok(changed)
    }

    /// `/data modify … merge`: компаунды `values` сливаются в каждую цель.
    pub fn merge(&self, root: &mut Tag, values: &[Tag]) -> Result<usize, PathError> {
        let mut merged = Compound::new();
        for value in values {
            if too_deep(value, 0) {
                return Err(PathError::TooDeep);
            }
            let Tag::Compound(value) = value else {
                return Err(PathError::ExpectedObject(value.clone()));
            };
            snbt::merge_compounds(&mut merged, value);
        }
        let mut changed = 0;
        for slot in self.get_or_create(root, &Tag::Compound(Compound::new()))? {
            match slot {
                Slot::Tree(Tag::Compound(target)) => {
                    let before = target.clone();
                    snbt::merge_compounds(target, &merged);
                    changed += usize::from(before != *target);
                }
                Slot::Tree(other) => return Err(PathError::ExpectedObject(other.clone())),
                Slot::Number(other) => return Err(PathError::ExpectedObject(other)),
            }
        }
        Ok(changed)
    }

    /// `NbtPath.remove`: число удалённых тегов.
    pub fn remove(&self, root: &mut Tag) -> usize {
        let Some(((last, _), parents)) = self.nodes.split_last() else {
            return 0;
        };
        let mut found = vec![root];
        for (node, _) in parents {
            found = found
                .into_iter()
                .flat_map(|tag| children(node, tag))
                .filter_map(|slot| match slot {
                    Slot::Tree(tag) => Some(tag),
                    Slot::Number(_) => None,
                })
                .collect();
        }
        found.into_iter().map(|tag| remove_in(last, tag)).sum()
    }

    /// Правка каждого тега по пути; недостающие создаются из `create`.
    pub fn edit(
        &self,
        root: &mut Tag,
        create: &Tag,
        mut edit: impl FnMut(&mut Tag),
    ) -> Result<(), PathError> {
        for tag in trees(self.get_or_create(root, create)?) {
            edit(tag);
        }
        Ok(())
    }

    fn nothing(&self, end: usize) -> PathError {
        PathError::NothingFound(self.text[..end].to_owned())
    }

    /// `getOrCreateParents`: всё до последнего узла.
    fn parents<'a>(&self, root: &'a mut Tag) -> Result<Vec<Slot<'a>>, PathError> {
        let mut found = vec![Slot::Tree(root)];
        for pair in self.nodes.windows(2) {
            let (node, end) = &pair[0];
            let shell = shell(&pair[1].0);
            found = trees(found)
                .flat_map(|tag| children_or(node, tag, &shell))
                .collect();
            if found.is_empty() {
                return Err(self.nothing(*end));
            }
        }
        Ok(found)
    }

    fn get_or_create<'a>(
        &self,
        root: &'a mut Tag,
        create: &Tag,
    ) -> Result<Vec<Slot<'a>>, PathError> {
        let Some((last, _)) = self.nodes.last() else {
            return Ok(vec![Slot::Tree(root)]);
        };
        let parents = self.parents(root)?;
        Ok(trees(parents)
            .flat_map(|tag| children_or(last, tag, create))
            .collect())
    }
}

fn peek(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

fn invalid(at: usize) -> PathSyntax {
    PathSyntax {
        key: "arguments.nbtpath.node.invalid",
        with: None,
        at,
    }
}

fn expect(text: &str, at: &mut usize, want: char) -> Result<(), PathSyntax> {
    if peek(text, *at) == Some(want) {
        *at += want.len_utf8();
        return Ok(());
    }
    Err(PathSyntax {
        key: "parsing.expected",
        with: Some(match want {
            '.' => ".",
            _ => "]",
        }),
        at: *at,
    })
}

fn read_node(text: &str, at: &mut usize, first: bool) -> Result<Node, PathSyntax> {
    match peek(text, *at) {
        Some('"' | '\'') => {
            let Some((name, used)) = snbt::quoted_prefix(&text[*at..]) else {
                return Err(PathSyntax {
                    key: "parsing.quote.expected.end",
                    with: None,
                    at: text.len(),
                });
            };
            *at += used;
            read_object(text, at, name)
        }
        Some('[') => {
            *at += 1;
            match peek(text, *at) {
                Some('{') => {
                    let pattern = read_pattern(text, at)?;
                    expect(text, at, ']')?;
                    Ok(Node::Element(pattern))
                }
                Some(']') => {
                    *at += 1;
                    Ok(Node::All)
                }
                _ => {
                    let rest = &text[*at..];
                    let end = rest
                        .find(|c: char| !matches!(c, '0'..='9' | '.' | '-'))
                        .unwrap_or(rest.len());
                    let index = rest[..end].parse().map_err(|_| PathSyntax {
                        key: if end == 0 {
                            "parsing.int.expected"
                        } else {
                            "parsing.int.invalid"
                        },
                        with: None,
                        at: *at,
                    })?;
                    *at += end;
                    expect(text, at, ']')?;
                    Ok(Node::Index(index))
                }
            }
        }
        Some('{') if first => Ok(Node::Root(read_pattern(text, at)?)),
        Some('{') => Err(invalid(*at)),
        _ => {
            let rest = &text[*at..];
            let end = rest
                .find([' ', '"', '\'', '[', ']', '.', '{', '}'])
                .unwrap_or(rest.len());
            if end == 0 {
                return Err(invalid(*at));
            }
            *at += end;
            read_object(text, at, rest[..end].to_owned())
        }
    }
}

fn read_object(text: &str, at: &mut usize, name: String) -> Result<Node, PathSyntax> {
    if name.is_empty() {
        return Err(invalid(*at));
    }
    if peek(text, *at) == Some('{') {
        return Ok(Node::Object(name, read_pattern(text, at)?));
    }
    Ok(Node::Child(name))
}

fn read_pattern(text: &str, at: &mut usize) -> Result<Compound, PathSyntax> {
    let Some((pattern, used)) = snbt::compound_prefix(&text[*at..]) else {
        return Err(PathSyntax {
            key: "argument.nbt.expected.compound",
            with: None,
            at: *at,
        });
    };
    *at += used;
    Ok(pattern)
}

/// `isTooDeep`: вложенность тега вместе с глубиной пути.
pub fn too_deep(tag: &Tag, depth: usize) -> bool {
    if depth >= MAX_DEPTH {
        return true;
    }
    match tag {
        Tag::Compound(map) => map.values().any(|tag| too_deep(tag, depth + 1)),
        Tag::List(list) => list.iter().any(|tag| too_deep(tag, depth + 1)),
        _ => false,
    }
}

/// `createPreferredParentTag`.
fn shell(next: &Node) -> Tag {
    match next {
        Node::Child(_) | Node::Object(..) | Node::Root(_) => Tag::Compound(Compound::new()),
        Node::Index(_) | Node::All | Node::Element(_) => Tag::List(Vec::new()),
    }
}

fn trees<'a>(slots: Vec<Slot<'a>>) -> impl Iterator<Item = &'a mut Tag> {
    slots.into_iter().filter_map(|slot| match slot {
        Slot::Tree(tag) => Some(tag),
        Slot::Number(_) => None,
    })
}

fn slot_of(size: usize, index: i32) -> Option<usize> {
    let at = if index < 0 {
        size as i64 + i64::from(index)
    } else {
        i64::from(index)
    };
    usize::try_from(at).ok().filter(|at| *at < size)
}

fn matches(pattern: &Compound, tag: &Tag) -> bool {
    snbt::compare_compound(pattern, tag)
}

/// Размер списка или типизированного массива; у прочих тегов его нет.
pub fn len(tag: &Tag) -> Option<usize> {
    Some(match tag {
        Tag::List(list) => list.len(),
        Tag::ByteArray(list) => list.len(),
        Tag::IntArray(list) => list.len(),
        Tag::LongArray(list) => list.len(),
        _ => return None,
    })
}

/// Элементы типизированного массива числами; у списка — `None`.
fn numbers(tag: &Tag) -> Option<Vec<Tag>> {
    Some(match tag {
        Tag::ByteArray(list) => list.iter().map(|n| Tag::Byte(*n)).collect(),
        Tag::IntArray(list) => list.iter().map(|n| Tag::Int(*n)).collect(),
        Tag::LongArray(list) => list.iter().map(|n| Tag::Long(*n)).collect(),
        _ => return None,
    })
}

fn step<'a>(node: &Node, found: Vec<Cow<'a, Tag>>) -> Vec<Cow<'a, Tag>> {
    let mut out = Vec::new();
    for tag in found {
        // Собственным тегом бывает только число из массива: детей у него нет.
        let Cow::Borrowed(tag) = tag else { continue };
        match (node, tag) {
            (Node::Child(name), Tag::Compound(map)) => {
                out.extend(map.get(name).map(Cow::Borrowed));
            }
            (Node::Object(name, pattern), Tag::Compound(map)) => out.extend(
                map.get(name)
                    .filter(|tag| matches(pattern, tag))
                    .map(Cow::Borrowed),
            ),
            (Node::Root(pattern), Tag::Compound(_)) if matches(pattern, tag) => {
                out.push(Cow::Borrowed(tag));
            }
            (Node::Element(pattern), Tag::List(list)) => out.extend(
                list.iter()
                    .filter(|tag| matches(pattern, tag))
                    .map(Cow::Borrowed),
            ),
            (Node::Index(index), Tag::List(list)) => {
                out.extend(slot_of(list.len(), *index).map(|at| Cow::Borrowed(&list[at])));
            }
            (Node::All, Tag::List(list)) => out.extend(list.iter().map(Cow::Borrowed)),
            (Node::Index(index), _) => {
                if let Some(list) = numbers(tag)
                    && let Some(at) = slot_of(list.len(), *index)
                {
                    out.push(Cow::Owned(list[at].clone()));
                }
            }
            (Node::All, _) => {
                out.extend(numbers(tag).unwrap_or_default().into_iter().map(Cow::Owned));
            }
            _ => {}
        }
    }
    out
}

/// Дети узла без создания недостающих (`Node.getTag`).
fn children<'a>(node: &Node, tag: &'a mut Tag) -> Vec<Slot<'a>> {
    if let (Node::Index(_) | Node::All, Some(list)) = (node, numbers(tag)) {
        return match node {
            Node::Index(index) => slot_of(list.len(), *index)
                .map(|at| Slot::Number(list[at].clone()))
                .into_iter()
                .collect(),
            _ => list.into_iter().map(Slot::Number).collect(),
        };
    }
    if let Node::Root(pattern) = node {
        let fits = matches!(tag, Tag::Compound(_)) && matches(pattern, tag);
        return fits.then_some(Slot::Tree(tag)).into_iter().collect();
    }
    match (node, tag) {
        (Node::Child(name), Tag::Compound(map)) => {
            map.get_mut(name).map(Slot::Tree).into_iter().collect()
        }
        (Node::Object(name, pattern), Tag::Compound(map)) => map
            .get_mut(name)
            .filter(|tag| matches(pattern, tag))
            .map(Slot::Tree)
            .into_iter()
            .collect(),
        (Node::Element(pattern), Tag::List(list)) => list
            .iter_mut()
            .filter(|tag| matches(pattern, tag))
            .map(Slot::Tree)
            .collect(),
        (Node::Index(index), Tag::List(list)) => slot_of(list.len(), *index)
            .map(|at| Slot::Tree(&mut list[at]))
            .into_iter()
            .collect(),
        (Node::All, Tag::List(list)) => list.iter_mut().map(Slot::Tree).collect(),
        _ => Vec::new(),
    }
}

/// То же с созданием недостающего из `create` (`Node.getOrCreateTag`).
fn children_or<'a>(node: &Node, tag: &'a mut Tag, create: &Tag) -> Vec<Slot<'a>> {
    match (node, &mut *tag) {
        (Node::Child(name), Tag::Compound(map)) => {
            if !map.contains_key(name) {
                map.insert(name.clone(), create.clone());
            }
        }
        (Node::Object(name, pattern), Tag::Compound(map)) => {
            if !map.contains_key(name) {
                map.insert(name.clone(), Tag::Compound(pattern.clone()));
            }
        }
        (Node::Element(pattern), Tag::List(list)) => {
            if !list.iter().any(|tag| matches(pattern, tag)) {
                list.push(Tag::Compound(pattern.clone()));
            }
        }
        (Node::All, target) if len(target) == Some(0) => {
            let _ = add(target, 0, create);
        }
        _ => {}
    }
    children(node, tag)
}

/// `CollectionTag.addTag`. `None` — номер вне списка, `Some(false)` — тег не
/// подходит массиву.
fn add(target: &mut Tag, at: i32, value: &Tag) -> Option<bool> {
    let size = len(target)?;
    // Массив сначала смотрит на тип, а уже потом на номер.
    if !matches!(target, Tag::List(_)) && snbt::number(value).is_none() {
        return Some(false);
    }
    let at = usize::try_from(at).ok().filter(|at| *at <= size)?;
    match target {
        Tag::List(list) => list.insert(at, value.clone()),
        Tag::ByteArray(list) => list.insert(at, snbt::as_long(value)? as i8),
        Tag::IntArray(list) => list.insert(at, snbt::as_long(value)? as i32),
        Tag::LongArray(list) => list.insert(at, snbt::as_long(value)?),
        _ => return None,
    }
    Some(true)
}

/// `CollectionTag.setTag`: `false` — тег не подходит массиву.
fn put(target: &mut Tag, at: usize, value: &Tag) -> bool {
    match target {
        Tag::List(list) => {
            list[at] = value.clone();
            return true;
        }
        _ if snbt::number(value).is_none() => return false,
        Tag::ByteArray(list) => list[at] = snbt::as_long(value).unwrap_or(0) as i8,
        Tag::IntArray(list) => list[at] = snbt::as_long(value).unwrap_or(0) as i32,
        Tag::LongArray(list) => list[at] = snbt::as_long(value).unwrap_or(0),
        _ => return false,
    }
    true
}

fn clear(target: &mut Tag) {
    match target {
        Tag::List(list) => list.clear(),
        Tag::ByteArray(list) => list.clear(),
        Tag::IntArray(list) => list.clear(),
        Tag::LongArray(list) => list.clear(),
        _ => {}
    }
}

/// `Node.setTag`: сколько мест изменилось.
fn set_in(node: &Node, parent: &mut Tag, value: &Tag) -> usize {
    match node {
        Node::Child(name) => {
            let Tag::Compound(map) = parent else { return 0 };
            usize::from(map.insert(name.clone(), value.clone()).as_ref() != Some(value))
        }
        Node::Object(name, pattern) => {
            let Tag::Compound(map) = parent else { return 0 };
            match map.get_mut(name) {
                Some(held) if matches(pattern, held) && held != value => {
                    *held = value.clone();
                    1
                }
                _ => 0,
            }
        }
        Node::Root(_) => 0,
        Node::Element(pattern) => {
            let Tag::List(list) = parent else { return 0 };
            if list.is_empty() {
                list.push(value.clone());
                return 1;
            }
            let mut changed = 0;
            for held in list {
                if matches(pattern, held) && held != value {
                    *held = value.clone();
                    changed += 1;
                }
            }
            changed
        }
        Node::Index(index) => {
            let Some(size) = len(parent) else { return 0 };
            let Some(at) = slot_of(size, *index) else {
                return 0;
            };
            let same = match numbers(parent) {
                Some(list) => list[at] == *value,
                None => matches!(parent, Tag::List(list) if list[at] == *value),
            };
            usize::from(!same && put(parent, at, value))
        }
        Node::All => {
            let Some(size) = len(parent) else { return 0 };
            if size == 0 {
                let _ = add(parent, 0, value);
                return 1;
            }
            let same = match (numbers(parent), &*parent) {
                (Some(list), _) => list.iter().filter(|tag| *tag == value).count(),
                (None, Tag::List(list)) => list.iter().filter(|tag| *tag == value).count(),
                _ => 0,
            };
            if same == size {
                return 0;
            }
            clear(parent);
            for at in 0..size {
                if add(parent, at as i32, value) != Some(true) {
                    return 0;
                }
            }
            size - same
        }
    }
}

/// `Node.removeTag`: сколько тегов удалено.
fn remove_in(node: &Node, parent: &mut Tag) -> usize {
    match (node, parent) {
        (Node::Child(name), Tag::Compound(map)) => usize::from(map.remove(name).is_some()),
        (Node::Object(name, pattern), Tag::Compound(map)) => {
            let fits = map.get(name).is_some_and(|tag| matches(pattern, tag));
            if fits {
                map.remove(name);
            }
            usize::from(fits)
        }
        (Node::Element(pattern), Tag::List(list)) => {
            let before = list.len();
            list.retain(|tag| !matches(pattern, tag));
            before - list.len()
        }
        (Node::Index(index), parent) => {
            let Some(at) = len(parent).and_then(|size| slot_of(size, *index)) else {
                return 0;
            };
            match parent {
                Tag::List(list) => drop(list.remove(at)),
                Tag::ByteArray(list) => drop(list.remove(at)),
                Tag::IntArray(list) => drop(list.remove(at)),
                Tag::LongArray(list) => drop(list.remove(at)),
                _ => return 0,
            }
            1
        }
        (Node::All, parent) => {
            let size = len(parent).unwrap_or(0);
            clear(parent);
            size
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(text: &str) -> Tag {
        snbt::parse_value(text).unwrap()
    }

    fn path(text: &str) -> NbtPath {
        NbtPath::parse(text).unwrap()
    }

    fn all(root: &str, text: &str) -> Vec<Tag> {
        let root = tag(root);
        path(text)
            .get(&root)
            .map(|found| found.into_iter().map(Cow::into_owned).collect())
            .unwrap_or_default()
    }

    #[test]
    fn every_node_reads_its_tags() {
        let root = "{Items:[{Slot:0b,id:\"a\"},{Slot:1b,id:\"b\"}],Pos:[I;5,6,7],a:{b:{c:1}}}";
        assert_eq!(all(root, "a.b.c"), [Tag::Int(1)]);
        assert_eq!(all(root, "a{b:{c:1}}.b.c"), [Tag::Int(1)]);
        assert!(all(root, "a{b:{c:2}}.b.c").is_empty());
        assert_eq!(all(root, "Items[{Slot:1b}].id"), [tag("\"b\"")]);
        assert_eq!(all(root, "Items[].id"), [tag("\"a\""), tag("\"b\"")]);
        assert_eq!(all(root, "Items[-1].id"), [tag("\"b\"")]);
        // Типизированный массив — тоже список.
        assert_eq!(all(root, "Pos[1]"), [Tag::Int(6)]);
        assert_eq!(all(root, "Pos[]").len(), 3);
        assert_eq!(all(root, "{a:{}}.Pos[0]"), [Tag::Int(5)]);
        assert!(all(root, "{x:1}.Pos").is_empty());
        assert_eq!(all(root, "\"a\".'b'.c"), [Tag::Int(1)]);
    }

    /// Ошибка называет путь до первого пустого узла.
    #[test]
    fn missing_node_names_the_part_that_failed() {
        let root = tag("{a:{b:1}}");
        let missing = |text: &str| path(text).get(&root).unwrap_err();
        assert_eq!(missing("a.x.y"), PathError::NothingFound("a.x".into()));
        assert_eq!(
            missing("a.b[0].c"),
            PathError::NothingFound("a.b[0]".into())
        );
    }

    #[test]
    fn syntax_errors_point_at_the_place() {
        let at = |text: &str| {
            let error = NbtPath::parse(text).unwrap_err();
            (error.key, error.at)
        };
        assert_eq!(at("a..b"), ("arguments.nbtpath.node.invalid", 2));
        assert_eq!(at("a[0]b"), ("parsing.expected", 4));
        assert_eq!(at("a[x]"), ("parsing.int.expected", 2));
        assert_eq!(at("a.{b:1}"), ("arguments.nbtpath.node.invalid", 2));
        assert_eq!(at("a[0"), ("parsing.expected", 3));
        // Точка в конце разрешена, как и в ванили.
        assert!(NbtPath::parse("a.").is_ok());
        let (read, used) = NbtPath::read("Items[{id:\"a b\"}] 1.0").unwrap();
        assert_eq!((read.as_str(), used), ("Items[{id:\"a b\"}]", 17));
    }

    #[test]
    fn set_creates_parents_and_counts_changes() {
        let mut root = tag("{}");
        assert_eq!(path("a.b").set(&mut root, &Tag::Int(1)), Ok(1));
        assert_eq!(root, tag("{a:{b:1}}"));
        assert_eq!(path("a.b").set(&mut root, &Tag::Int(1)), Ok(0));
        // Образец сам становится элементом, если подходящего нет.
        assert_eq!(path("l[{k:1}].v").set(&mut root, &Tag::Int(2)), Ok(1));
        assert_eq!(
            all("{l:[{k:1,v:2}]}", "l"),
            [path("l").first(&root).unwrap()]
        );
        // Элемента с таким номером нет, и ваниль его не создаёт.
        assert_eq!(
            path("n[3].v").set(&mut root, &Tag::Int(2)),
            Err(PathError::NothingFound("n[3]".into()))
        );
        let mut list = tag("{l:[1,2,3]}");
        assert_eq!(path("l[]").set(&mut list, &Tag::Int(2)), Ok(2));
        assert_eq!(list, tag("{l:[2,2,2]}"));
        // В массив чисел строка не ложится.
        let mut array = tag("{l:[I;1,2]}");
        assert_eq!(path("l[0]").set(&mut array, &tag("\"x\"")), Ok(0));
        assert_eq!(path("l[0]").set(&mut array, &Tag::Byte(9)), Ok(1));
        assert_eq!(array, tag("{l:[I;9,2]}"));
    }

    #[test]
    fn insert_counts_from_both_ends() {
        let mut root = tag("{l:[1,2]}");
        let one = |n| [Tag::Int(n)];
        assert_eq!(path("l").insert(&mut root, -1, &one(3)), Ok(1));
        assert_eq!(path("l").insert(&mut root, 0, &one(0)), Ok(1));
        assert_eq!(path("l").insert(&mut root, -2, &one(9)), Ok(1));
        assert_eq!(root, tag("{l:[0,1,2,9,3]}"));
        assert_eq!(
            path("l").insert(&mut root, 9, &one(1)),
            Err(PathError::InvalidIndex(9))
        );
        // Недостающий список создаётся.
        assert_eq!(path("n.m").insert(&mut root, -1, &one(1)), Ok(1));
        assert_eq!(path("n.m[0]").first(&root), Some(Tag::Int(1)));
        assert_eq!(
            path("l[0]").insert(&mut root, 0, &one(1)),
            Err(PathError::ExpectedList(Tag::Int(0)))
        );
        let several = [Tag::Int(7), Tag::Int(8)];
        assert_eq!(path("n.m").insert(&mut root, 0, &several), Ok(1));
        assert_eq!(path("n").first(&root), Some(tag("{m:[7,8,1]}")));
    }

    #[test]
    fn merge_and_remove() {
        let mut root = tag("{l:[{a:1},{a:2,b:1}],x:5}");
        let patch = [tag("{b:1}")];
        // Второй элемент уже содержит `b:1` и изменённым не считается.
        assert_eq!(path("l[]").merge(&mut root, &patch), Ok(1));
        assert_eq!(
            path("x").merge(&mut root, &patch),
            Err(PathError::ExpectedObject(Tag::Int(5)))
        );
        assert_eq!(path("l[{a:2}]").remove(&mut root), 1);
        assert_eq!(path("l[0].b").remove(&mut root), 1);
        assert_eq!(path("x").remove(&mut root), 1);
        assert_eq!(path("x").remove(&mut root), 0);
        assert_eq!(root, tag("{l:[{a:1}]}"));
        assert_eq!(path("l[]").remove(&mut root), 1);
        assert_eq!(root, tag("{l:[]}"));
    }
}
