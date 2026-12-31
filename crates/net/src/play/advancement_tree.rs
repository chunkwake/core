//! Дерево достижений: индекс критериев по триггеру, видимая игроку часть
//! (`AdvancementVisibilityEvaluator`), раскладка (`TreeNodePosition`) и
//! отправка раз в тик (`PlayerAdvancements.flushDirty`).

use super::advancements::{AdvancementCriterion, AdvancementDef, SlotCounts, full};
use super::*;

/// Номер достижения и номер критерия в нём.
pub(super) type Key = (u32, u32);

/// Слоты инвентаря в окне игрока: броня, рюкзак, хотбар и вторая рука.
/// Сетка крафта инвентарём не считается.
const CARRIED: std::ops::Range<usize> = 5..46;

/// Инвентарь при прошлой проверке `inventory_changed`.
pub(super) type Seen = Box<[Slot; CARRIED.end - CARRIED.start]>;

/// Связи дерева: дети каждого узла подряд и его корень.
#[derive(Debug, Default)]
pub(super) struct Tree {
    starts: Vec<u32>,
    children: Vec<u32>,
    root: Vec<u32>,
}

#[own_unit]
impl Tree {
    pub(super) fn new(defs: &[AdvancementDef]) -> Self {
        let ids: FastMap<&str, u32> = defs
            .iter()
            .enumerate()
            .map(|(i, def)| (def.id.as_str(), i as u32))
            .collect();
        let parents: Vec<Option<u32>> = defs
            .iter()
            .map(|def| ids.get(def.parent.as_deref()?).copied())
            .collect();
        let mut starts = vec![0u32; defs.len() + 1];
        for parent in parents.iter().flatten() {
            starts[*parent as usize + 1] += 1;
        }
        for i in 0..defs.len() {
            starts[i + 1] += starts[i];
        }
        let mut at = starts.clone();
        let mut children = vec![0; parents.iter().flatten().count()];
        for (i, parent) in parents.iter().enumerate() {
            if let Some(parent) = parent {
                let slot = &mut at[*parent as usize];
                children[*slot as usize] = i as u32;
                *slot += 1;
            }
        }
        let root = (0..defs.len() as u32)
            .map(|mut i| {
                // Петля родителей в датапаке не должна вешать запуск.
                for _ in 0..defs.len() {
                    match parents[i as usize] {
                        Some(parent) => i = parent,
                        None => break,
                    }
                }
                i
            })
            .collect();
        Self {
            starts,
            children,
            root,
        }
    }

    fn children(&self, node: u32) -> &[u32] {
        let node = node as usize;
        &self.children[self.starts[node] as usize..self.starts[node + 1] as usize]
    }

    fn roots(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.root.len() as u32).filter(|&i| self.root[i as usize] == i)
    }
}

/// `AdvancementVisibilityEvaluator.VisibilityRule`.
#[derive(Clone, Copy, PartialEq)]
enum Rule {
    Show,
    Hide,
    NoChange,
}

/// Обход одного дерева: `visit(узел, видно ли его)`. Узел виден, если получен
/// сам или кто-то из потомков, либо если полученный предок не дальше двух
/// шагов и между ними нет скрытых.
fn evaluate(
    defs: &[AdvancementDef],
    tree: &Tree,
    node: u32,
    above: [Rule; 2],
    done: &FastSet<u32>,
    visit: &mut impl FnMut(u32, bool),
) -> bool {
    let own = done.contains(&node);
    let rule = match &defs[node as usize].display {
        None => Rule::Hide,
        Some(_) if own => Rule::Show,
        Some(display) if display.hidden => Rule::Hide,
        Some(_) => Rule::NoChange,
    };
    let mut any = own;
    for &child in tree.children(node) {
        any |= evaluate(defs, tree, child, [rule, above[0]], done, visit);
    }
    let near = [rule, above[0], above[1]];
    let shown = near.into_iter().find(|&rule| rule != Rule::NoChange) == Some(Rule::Show);
    visit(node, any || shown);
    any
}

/// Критерии, разложенные по событию: на шаг игрока или подобранный предмет
/// проверяются только те, что его ждут, а не все две тысячи достижений.
#[derive(Debug, Default)]
pub(super) struct Index {
    triggers: FastMap<String, Vec<Key>>,
    /// `inventory_changed` с одним предикатом — по номеру предмета.
    items: FastMap<i32, Vec<Key>>,
    /// Остальные `inventory_changed`: наборы предметов и число занятых ячеек.
    loose: Vec<Key>,
    /// `recipe_unlocked` — по рецепту без `minecraft:`.
    recipes: FastMap<String, Vec<Key>>,
}

/// Что игрок уже видит и что ему ещё не отправлено.
#[derive(Debug, Default)]
pub(super) struct View {
    visible: FastSet<u32>,
    changed: Vec<u32>,
    roots: Vec<u32>,
    /// Первый пакет ушёл: до него клиент ещё не вошёл в мир.
    sent: bool,
    /// Триггер `tick` уже проверен.
    ticked: bool,
}

/// `TreeNodePosition`: узел раскладки Уокера.
#[derive(Clone, Debug)]
struct Place {
    def: usize,
    parent: Option<usize>,
    previous: Option<usize>,
    index: i32,
    children: Vec<usize>,
    ancestor: usize,
    thread: Option<usize>,
    x: i32,
    y: f32,
    modifier: f32,
    change: f32,
    shift: f32,
}

struct Layout(Vec<Place>);

#[own_unit]
impl Layout {
    fn add(
        &mut self,
        defs: &[AdvancementDef],
        tree: &Tree,
        def: u32,
        parent: Option<usize>,
        previous: Option<usize>,
    ) -> usize {
        let at = self.0.len();
        let (index, x) = parent.map_or((1, 0), |p| {
            (self.0[p].children.len() as i32 + 1, self.0[p].x + 1)
        });
        self.0.push(Place {
            def: def as usize,
            parent,
            previous,
            index,
            children: Vec::new(),
            ancestor: at,
            thread: None,
            x,
            y: -1.0,
            modifier: 0.0,
            change: 0.0,
            shift: 0.0,
        });
        self.add_children(defs, tree, def, at, None);
        at
    }

    /// Достижение без показа пропускается, его дети встают на его место.
    fn add_children(
        &mut self,
        defs: &[AdvancementDef],
        tree: &Tree,
        def: u32,
        at: usize,
        mut previous: Option<usize>,
    ) -> Option<usize> {
        for &child in tree.children(def) {
            previous = if defs[child as usize].display.is_some() {
                let node = self.add(defs, tree, child, Some(at), previous);
                self.0[at].children.push(node);
                Some(node)
            } else {
                self.add_children(defs, tree, child, at, previous)
            };
        }
        previous
    }

    fn first_walk(&mut self, at: usize) {
        let before = self.0[at].previous.map(|p| self.0[p].y + 1.0);
        let children = self.0[at].children.clone();
        let (Some(&first), Some(&last)) = (children.first(), children.last()) else {
            self.0[at].y = before.unwrap_or(0.0);
            return;
        };
        let mut default = first;
        for &child in &children {
            self.first_walk(child);
            default = self.apportion(child, default);
        }
        let (mut shift, mut change) = (0.0, 0.0);
        for &child in children.iter().rev() {
            let child = &mut self.0[child];
            child.y += shift;
            child.modifier += shift;
            change += child.change;
            shift += child.shift + change;
        }
        let middle = (self.0[first].y + self.0[last].y) / 2.0;
        self.0[at].y = before.unwrap_or(middle);
        if before.is_some() {
            self.0[at].modifier = self.0[at].y - middle;
        }
    }

    fn left(&self, at: usize) -> Option<usize> {
        let place = &self.0[at];
        place.thread.or_else(|| place.children.first().copied())
    }

    fn right(&self, at: usize) -> Option<usize> {
        let place = &self.0[at];
        place.thread.or_else(|| place.children.last().copied())
    }

    /// Раздвигает поддерево `at` с соседями слева.
    fn apportion(&mut self, at: usize, default: usize) -> usize {
        let (Some(previous), Some(parent)) = (self.0[at].previous, self.0[at].parent) else {
            return default;
        };
        let (mut inner, mut outer) = (at, at);
        let mut left = previous;
        let mut far = self.0[parent].children[0];
        let mut inner_sum = self.0[at].modifier;
        let mut outer_sum = inner_sum;
        let mut left_sum = self.0[left].modifier;
        let mut far_sum = self.0[far].modifier;
        while let (Some(next_left), Some(next_inner)) = (self.right(left), self.left(inner)) {
            left = next_left;
            inner = next_inner;
            // Внешние контуры не короче внутренних.
            far = self.left(far).unwrap_or(far);
            outer = self.right(outer).unwrap_or(outer);
            self.0[outer].ancestor = at;
            let shift = self.0[left].y + left_sum - (self.0[inner].y + inner_sum) + 1.0;
            if shift > 0.0 {
                let ancestor = self.0[left].ancestor;
                let from = if self.0[parent].children.contains(&ancestor) {
                    ancestor
                } else {
                    default
                };
                self.move_subtree(from, at, shift);
                inner_sum += shift;
                outer_sum += shift;
            }
            left_sum += self.0[left].modifier;
            inner_sum += self.0[inner].modifier;
            far_sum += self.0[far].modifier;
            outer_sum += self.0[outer].modifier;
        }
        if let (Some(next), None) = (self.right(left), self.right(outer)) {
            self.0[outer].thread = Some(next);
            self.0[outer].modifier += left_sum - outer_sum;
            return default;
        }
        if let (Some(next), None) = (self.left(inner), self.left(far)) {
            self.0[far].thread = Some(next);
            self.0[far].modifier += inner_sum - far_sum;
        }
        at
    }

    fn move_subtree(&mut self, from: usize, to: usize, shift: f32) {
        let between = (self.0[to].index - self.0[from].index) as f32;
        if between != 0.0 {
            self.0[to].change -= shift / between;
            self.0[from].change += shift / between;
        }
        let place = &mut self.0[to];
        place.shift += shift;
        place.y += shift;
        place.modifier += shift;
    }

    fn second_walk(&mut self, at: usize, sum: f32, mut min: f32) -> f32 {
        let place = &mut self.0[at];
        place.y += sum;
        min = min.min(place.y);
        let sum = sum + place.modifier;
        for child in place.children.clone() {
            min = self.second_walk(child, sum, min);
        }
        min
    }
}

/// `TreeNodePosition.run` для каждого корня с показом.
pub(super) fn arrange(defs: &mut [AdvancementDef]) {
    let tree = Tree::new(defs);
    for root in tree.roots() {
        if defs[root as usize].display.is_none() {
            continue;
        }
        let mut layout = Layout(Vec::new());
        layout.add(defs, &tree, root, None, None);
        layout.first_walk(0);
        let min = layout.second_walk(0, 0.0, layout.0[0].y);
        for place in &layout.0 {
            let def = &mut defs[place.def];
            def.x = place.x as f32;
            def.y = place.y - min.min(0.0);
        }
    }
}

#[own_unit]
impl PlayPlan {
    fn adv_index(&self) -> &Index {
        let table = &self.survival.advancements;
        table.triggers(|defs| {
            let mut out = Index::default();
            for (d, def) in defs.iter().enumerate() {
                for (c, criterion) in def.criteria.iter().enumerate() {
                    let key = (d as u32, c as u32);
                    self.index_criterion(&mut out, key, criterion);
                }
            }
            out
        })
    }

    fn index_criterion(&self, out: &mut Index, key: Key, criterion: &AdvancementCriterion) {
        let short = |id: &str| id.trim_start_matches("minecraft:").to_owned();
        match criterion.trigger {
            "minecraft:inventory_changed" => {
                let alone = criterion.item_sets.is_empty() && criterion.slots.is_none();
                if !alone || criterion.items.is_empty() {
                    out.loose.push(key);
                    return;
                }
                for want in &criterion.items {
                    for item in self.items_of(want) {
                        let list = out.items.entry(item).or_default();
                        if list.last() != Some(&key) {
                            list.push(key);
                        }
                    }
                }
            }
            "minecraft:recipe_unlocked" if !criterion.recipes.is_empty() => {
                for recipe in &criterion.recipes {
                    out.recipes.entry(short(recipe)).or_default().push(key);
                }
            }
            "minecraft:impossible" => {}
            trigger => match out.triggers.get_mut(trigger) {
                Some(list) => list.push(key),
                None => {
                    out.triggers.insert(trigger.to_owned(), vec![key]);
                }
            },
        }
    }

    /// Номера предметов по имени или `#тегу`.
    fn items_of(&self, want: &str) -> Vec<i32> {
        let full = |name: &str| match name.contains(':') {
            true => name.to_owned(),
            false => format!("minecraft:{name}"),
        };
        match want.strip_prefix('#') {
            Some(tag) => {
                let tag = self.survival.item_tags.get(&full(tag));
                let names = tag.into_iter().flatten();
                names.filter_map(|name| self.item_id(name)).collect()
            }
            None => self.item_id(&full(want)).into_iter().collect(),
        }
    }

    /// `SimpleCriterionTrigger.trigger`: сперва собирает подошедшие критерии,
    /// потом выдаёт. У полученного достижения слушателей больше нет.
    pub(super) fn advancement_run(
        &self,
        uuid: Uuid,
        trigger: &str,
        accept: impl Fn(&AdvancementCriterion) -> bool,
    ) {
        if let Some(keys) = self.adv_index().triggers.get(trigger) {
            self.award_matching(uuid, keys, accept);
        }
    }

    fn award_matching(
        &self,
        uuid: Uuid,
        keys: &[Key],
        accept: impl Fn(&AdvancementCriterion) -> bool,
    ) {
        let defs = &self.survival.advancements;
        let mut open: Vec<Key> = {
            let all = self.advancement_progress.lock().unwrap();
            let progress = all.get(&uuid);
            let waits = |&&(d, c): &&Key| {
                let def = &defs[d as usize];
                let held = progress.and_then(|p| p.get(&def.id));
                !held.is_some_and(|held| {
                    held.contains_key(&def.criteria[c as usize].name) || Self::adv_done(held, def)
                })
            };
            keys.iter().filter(waits).copied().collect()
        };
        open.retain(|&(d, c)| accept(&defs[d as usize].criteria[c as usize]));
        for (d, c) in open {
            self.award_criterion(uuid, d, &defs[d as usize].criteria[c as usize].name);
        }
    }

    /// `PlayerAdvancements.award`: критерий, награды и объявление. `false` —
    /// уже получен или плагин отменил выдачу.
    pub(super) fn award_criterion(&self, uuid: Uuid, index: u32, criterion: &str) -> bool {
        let def = &self.survival.advancements[index as usize];
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let finished = {
            let mut all = self.advancement_progress.lock().unwrap();
            let held = all.entry(uuid).or_default();
            let held = held.entry(def.id.clone()).or_default();
            if held.contains_key(criterion) {
                return false;
            }
            let was = Self::adv_done(held, def);
            held.insert(criterion.to_owned(), now);
            !was && Self::adv_done(held, def)
        };
        // Событие видит критерий уже выданным, отмена забирает его назад.
        if self.event_listens(crate::live::Event::PlayerAdvancementCriterionGrant)
            && self.criterion_vetoed(uuid, &def.id, criterion)
        {
            let mut all = self.advancement_progress.lock().unwrap();
            if let Some(progress) = all.get_mut(&uuid)
                && let Some(held) = progress.get_mut(&def.id)
            {
                held.remove(criterion);
                if held.is_empty() {
                    progress.remove(&def.id);
                }
            }
            return false;
        }
        self.mark_advancement(uuid, index, finished);
        if finished {
            // `AdvancementRewards.grant`.
            if def.experience != 0 || !def.loot.is_empty() || def.function.is_some() {
                // Выдача идёт под чужими замками: она дождётся конца тика.
                let mut queue = self.advancement_rewards.lock().unwrap();
                queue.push((uuid, index));
            }
            if !def.recipes.is_empty() {
                self.recipe_give(uuid, &def.recipes);
            }
            self.announce_advancement(uuid, &def.id);
        }
        true
    }

    /// Прогресс уйдёт в конце тика; `visibility` — пересчитать и дерево.
    pub(super) fn mark_advancement(&self, uuid: Uuid, index: u32, visibility: bool) {
        let mut views = self.advancement_views.lock().unwrap();
        let view = views.entry(uuid).or_default();
        view.changed.push(index);
        if visibility {
            let root = self.adv_tree().root[index as usize];
            if !view.roots.contains(&root) {
                view.roots.push(root);
            }
            view.ticked = false;
        }
    }

    fn adv_tree(&self) -> &Tree {
        self.survival.advancements.tree()
    }

    /// `RecipeUnlockedTrigger` для набора рецептов.
    pub(crate) fn advancement_recipes_unlocked(&self, uuid: Uuid, ids: &[String]) {
        let index = self.adv_index();
        for id in ids {
            if let Some(keys) = index.recipes.get(id.trim_start_matches("minecraft:")) {
                self.award_matching(uuid, keys, |_| true);
            }
        }
        self.advancement_run(uuid, "minecraft:recipe_unlocked", |_| true);
    }

    /// Достижения за тик: инвентарь, триггер `tick`, опыт и отправка.
    pub(super) fn tick_advancements(&self) {
        for (uuid, items, slots) in self.changed_inventories() {
            self.inventory_triggers(uuid, &items, &slots[..]);
        }
        let fresh: Vec<Uuid> = {
            let mut views = self.advancement_views.lock().unwrap();
            let waits = views
                .iter_mut()
                .filter(|(_, view)| view.sent && !view.ticked);
            waits
                .map(|(uuid, view)| {
                    view.ticked = true;
                    *uuid
                })
                .collect()
        };
        for uuid in fresh {
            self.advancement_run(uuid, "minecraft:tick", |_| true);
        }
        let rewards = std::mem::take(&mut *self.advancement_rewards.lock().unwrap());
        for (uuid, index) in rewards {
            self.grant_rewards(uuid, index);
        }
        self.flush_advancements();
    }

    /// `AdvancementRewards.grant`, кроме рецептов: их выдают сразу.
    fn grant_rewards(&self, uuid: Uuid, index: u32) {
        let Some(def) = self.survival.advancements.get(index as usize) else {
            return;
        };
        if def.experience != 0 {
            let change = crate::xp::XpChange::Points(def.experience);
            self.push_control(uuid, crate::live::Control::Xp(change));
        }
        if def.loot.is_empty() && def.function.is_none() {
            return;
        }
        let Some(player) = self.command_target(uuid) else {
            return;
        };
        let _there = enter_dim(self.player_dim(uuid));
        let cell = player.pos.map(|v| v.floor() as i32);
        for table in &def.loot {
            for stack in self.table_loot(&full(table), Some(cell), None, 0) {
                self.give_item(
                    uuid,
                    stack.item,
                    stack.count,
                    stack.extra,
                    stack.damage,
                    true,
                );
            }
        }
        if let Some(function) = &def.function {
            // Права гейм-мастера, без ответов в чат.
            let source = commands::Source {
                inform_admins: false,
                ..commands::Source::player(uuid, player.name, 2)
            };
            let ctx = commands::Context::at(self, player.pos, player.yaw, player.pitch);
            if let Err(error) = commands::function::run(&ctx, &source, function) {
                tracing::warn!("advancement {}: {error}", def.id);
            }
        }
    }

    /// `ContainerListener.slotChanged`: игроки, у которых сменилась хоть одна
    /// ячейка, предметы в этих ячейках и весь инвентарь.
    fn changed_inventories(&self) -> Vec<(Uuid, Vec<i32>, Seen)> {
        let live = self.live.lock().unwrap();
        let mut seen = self.inventory_seen.lock().unwrap();
        let mut out = Vec::new();
        for (&uuid, live) in live.iter() {
            let now = &live.slots[CARRIED];
            let was = seen.entry(uuid).or_insert_with(|| Box::new([None; 41]));
            if was[..] == *now {
                continue;
            }
            let mut items: Vec<i32> = was
                .iter()
                .zip(now)
                .filter(|(was, now)| was != now)
                .filter_map(|(_, now)| now.map(|stack| stack.item))
                .collect();
            items.sort_unstable();
            items.dedup();
            was.copy_from_slice(now);
            out.push((uuid, items, was.clone()));
        }
        out
    }

    /// `InventoryChangeTrigger`: один предикат смотрит на сменившийся предмет,
    /// набор — на весь инвентарь.
    fn inventory_triggers(&self, uuid: Uuid, items: &[i32], slots: &[Slot]) {
        let index = self.adv_index();
        for keys in items.iter().filter_map(|item| index.items.get(item)) {
            self.award_matching(uuid, keys, |_| true);
        }
        self.award_matching(uuid, &index.loose, |criterion| {
            if !criterion
                .slots
                .is_none_or(|want| self.slots_fit(want, slots))
            {
                return false;
            }
            let has = |wants: &Vec<String>| {
                let mut held = slots.iter().flatten();
                held.any(|stack| {
                    let name = self.item_name(stack.item);
                    wants.iter().any(|want| self.item_matches(want, name))
                })
            };
            if criterion.item_sets.is_empty() {
                criterion.items.is_empty() || has(&criterion.items)
            } else {
                criterion.item_sets.iter().all(has)
            }
        });
    }

    /// `InventoryChangeTrigger.Slots`: занятые, полные и пустые ячейки.
    fn slots_fit(&self, want: SlotCounts, slots: &[Slot]) -> bool {
        let occupied = slots.iter().flatten().count() as i32;
        let full = slots
            .iter()
            .flatten()
            .filter(|stack| stack.count >= self.max_stack(stack.item))
            .count() as i32;
        let empty = slots.len() as i32 - occupied;
        let fits = |bounds: Option<(i32, i32)>, n: i32| {
            bounds.is_none_or(|(min, max)| (min..=max).contains(&n))
        };
        fits(want.occupied, occupied) && fits(want.full, full) && fits(want.empty, empty)
    }

    /// `PlayerAdvancements.flushDirty` у всех, кому есть что отправить.
    fn flush_advancements(&self) {
        let waiting: Vec<Uuid> = {
            let views = self.advancement_views.lock().unwrap();
            let waits = |view: &View| view.sent && !view.changed.is_empty();
            let waiting = views.iter().filter(|(_, view)| waits(view));
            waiting.map(|(uuid, _)| *uuid).collect()
        };
        for uuid in waiting {
            if let Some(packet) = self.advancement_update(uuid, false) {
                self.send_to(uuid, packet);
            }
        }
    }

    /// Первый пакет при входе: видимая часть дерева и её прогресс.
    pub(crate) fn full_advancement_packet(&self, uuid: Uuid) -> Option<Vec<u8>> {
        if self.survival.advancements.is_empty() {
            return None;
        }
        self.advancement_views.lock().unwrap().remove(&uuid);
        self.advancement_update(uuid, true)
    }

    /// Отправляет первый пакет игроку без сессии ([`Self::present_player`]).
    pub fn enter_advancements(&self, uuid: Uuid) {
        if let Some(packet) = self.full_advancement_packet(uuid) {
            self.send_to(uuid, packet);
        }
    }

    /// Достижения, которые игрок сейчас видит, по алфавиту.
    pub fn visible_advancements(&self, uuid: Uuid) -> Vec<String> {
        let views = self.advancement_views.lock().unwrap();
        let visible = views.get(&uuid).into_iter().flat_map(|view| &view.visible);
        let defs = &self.survival.advancements;
        let mut out: Vec<String> = visible.map(|&i| defs[i as usize].id.clone()).collect();
        out.sort();
        out
    }

    fn advancement_update(&self, uuid: Uuid, first: bool) -> Option<Vec<u8>> {
        let defs = &self.survival.advancements;
        let tree = self.adv_tree();
        let mut views = self.advancement_views.lock().unwrap();
        let view = views.entry(uuid).or_default();
        let mut changed = std::mem::take(&mut view.changed);
        let roots = match first {
            true => tree.roots().collect(),
            false => std::mem::take(&mut view.roots),
        };
        view.sent = true;
        let nothing = AdvProgress::default();
        let all = self.advancement_progress.lock().unwrap();
        let progress = all.get(&uuid).unwrap_or(&nothing);
        let (mut added, mut removed) = (Vec::new(), Vec::new());
        if !roots.is_empty() {
            let done: FastSet<u32> = progress
                .iter()
                .filter_map(|(id, held)| Some((defs.index(id)?, held)))
                .filter(|(i, held)| Self::adv_done(held, &defs[*i]))
                .map(|(i, _)| i as u32)
                .collect();
            for root in roots {
                let above = [Rule::NoChange; 2];
                evaluate(defs, tree, root, above, &done, &mut |node, shown| {
                    if shown && view.visible.insert(node) {
                        added.push(node);
                    } else if !shown && view.visible.remove(&node) {
                        removed.push(node);
                    }
                });
            }
        }
        changed.extend(&added);
        changed.sort_unstable();
        changed.dedup();
        changed.retain(|node| view.visible.contains(node));
        if !first && changed.is_empty() && added.is_empty() && removed.is_empty() {
            return None;
        }
        Some(self.advancement_packet(first, &added, &removed, &changed, progress))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: &str, parent: Option<&str>, display: bool, hidden: bool) -> AdvancementDef {
        let mut json = serde_json::json!({"criteria": {"c": {"trigger": "minecraft:impossible"}}});
        if let Some(parent) = parent {
            json["parent"] = super::advancements::full(parent).into();
        }
        if display {
            json["display"] = serde_json::json!({
                "icon": {"id": "minecraft:stone"}, "title": id, "description": "", "hidden": hidden,
            });
        }
        super::super::advancements::parse_advancement(id, &json).unwrap()
    }

    fn visible(defs: &[AdvancementDef], done: &[u32]) -> Vec<String> {
        let tree = Tree::new(defs);
        let done = done.iter().copied().collect();
        let mut out = Vec::new();
        for root in tree.roots() {
            evaluate(
                defs,
                &tree,
                root,
                [Rule::NoChange; 2],
                &done,
                &mut |node, shown| {
                    if shown {
                        out.push(defs[node as usize].id.clone());
                    }
                },
            );
        }
        out.sort();
        out
    }

    #[test]
    fn two_steps_from_a_finished_advancement_are_visible() {
        let chain = [
            def("a", None, true, false),
            def("b", Some("a"), true, false),
            def("c", Some("b"), true, false),
            def("d", Some("c"), true, false),
            def("e", Some("a"), true, true),
        ];
        assert!(visible(&chain, &[]).is_empty());
        assert_eq!(visible(&chain, &[0]), ["a", "b", "c"]);
        // Полученный потомок открывает всю цепочку до корня.
        assert_eq!(visible(&chain, &[2]), ["a", "b", "c", "d"]);
        // Скрытое видно, только когда получено.
        assert_eq!(visible(&chain, &[4]), ["a", "e"]);
    }

    #[test]
    fn recipe_advancements_show_only_when_done() {
        let defs = [
            def("recipes/root", None, false, false),
            def("recipes/x", Some("recipes/root"), false, false),
            def("recipes/y", Some("recipes/root"), false, false),
        ];
        assert_eq!(visible(&defs, &[2]), ["recipes/root", "recipes/y"]);
    }

    #[test]
    fn children_are_spread_around_the_parent() {
        let mut defs = [
            def("a", None, true, false),
            def("b", Some("a"), true, false),
            def("c", Some("a"), true, false),
            def("d", Some("b"), true, false),
            def("e", Some("b"), true, false),
            def("f", Some("c"), true, false),
        ];
        arrange(&mut defs);
        let at: Vec<(f32, f32)> = defs.iter().map(|d| (d.x, d.y)).collect();
        assert_eq!(
            at,
            [
                (0.0, 1.25),
                (1.0, 0.5),
                (1.0, 2.0),
                (2.0, 0.0),
                (2.0, 1.0),
                (2.0, 2.0)
            ]
        );
    }
}
