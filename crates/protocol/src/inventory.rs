//! Предметы, инвентарь игрока, здоровье и респаун.

use crate::play::{SpawnInfo, write_spawn_info};
use crate::{Reader, Result, Writer};

/// Стопка предметов: ID в реестре `item`, количество и износ (`minecraft:damage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stack {
    pub item: i32,
    pub count: i32,
    pub damage: i32,
    /// Остальные компоненты ([`crate::components`]): 0 — нет.
    pub extra: u32,
}

impl Stack {
    pub fn new(item: i32, count: i32) -> Self {
        Self {
            item,
            count,
            damage: 0,
            extra: 0,
        }
    }

    /// Та же вещь (для складывания в стопку): тип, износ и компоненты.
    pub fn same_kind(&self, o: &Stack) -> bool {
        self.item == o.item && self.damage == o.damage && self.extra == o.extra
    }
}

/// Номер компонента `minecraft:damage` в реестре `data_component_type` (ставится при старте).
pub static DAMAGE_COMPONENT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Слот: `None` — пусто.
pub type Slot = Option<Stack>;

fn book_page_count(kind: i32, payload: &[u8]) -> Option<i32> {
    use crate::components::{
        WRITABLE_BOOK_CONTENT_COMPONENT, WRITTEN_BOOK_CONTENT_COMPONENT, id_of,
    };
    let mut r = Reader::new(payload);
    let count = if kind == id_of(&WRITABLE_BOOK_CONTENT_COMPONENT) {
        r.var_int().ok()?
    } else if kind == id_of(&WRITTEN_BOOK_CONTENT_COMPONENT) {
        r.string(32).ok()?;
        if r.bool().ok()? {
            r.string(32).ok()?;
        }
        r.string(32767).ok()?;
        r.var_int().ok()?;
        r.var_int().ok()?
    } else {
        return None;
    };
    (0..=100).contains(&count).then_some(count.max(1))
}

/// `Filterable.streamCodec`: значение и необязательная отфильтрованная версия.
fn read_filterable(
    r: &mut Reader,
    read: &dyn Fn(&mut Reader) -> Result<String>,
) -> Result<crate::components::Filterable> {
    let raw = read(r)?;
    let filtered = if r.bool()? { Some(read(r)?) } else { None };
    Ok((raw, filtered))
}

fn write_filterable(
    w: &mut Writer,
    v: &crate::components::Filterable,
    write: &dyn Fn(&mut Writer, &str),
) {
    write(w, &v.0);
    w.bool(v.1.is_some());
    if let Some(f) = &v.1 {
        write(w, f);
    }
}

/// Тело `writable_book_content` / `written_book_content` (`WritableBookContent`
/// и `WrittenBookContent.STREAM_CODEC`).
fn read_book(r: &mut Reader, written: bool) -> Result<crate::components::Book> {
    use crate::components::Book;
    let text = |r: &mut Reader| Ok(crate::text::read_component(r)?.to_string());
    if !written {
        let n = r.var_int()?;
        if !(0..=100).contains(&n) {
            return Err(crate::ProtocolError::BadLength(n));
        }
        let mut pages = Vec::with_capacity(n as usize);
        for _ in 0..n {
            pages.push(read_filterable(r, &|r| Ok(r.string(1024)?.to_owned()))?);
        }
        return Ok(Book::writable(pages));
    }
    let title = read_filterable(r, &|r| Ok(r.string(32)?.to_owned()))?;
    let author = r.string(32767)?.to_owned();
    let generation = r.var_int()?;
    let n = r.var_int()?;
    if !(0..=100).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut pages = Vec::with_capacity(n as usize);
    for _ in 0..n {
        pages.push(read_filterable(r, &text)?);
    }
    Ok(Book {
        written: true,
        pages,
        title,
        author,
        generation,
        resolved: r.bool()?,
    })
}

fn write_book(w: &mut Writer, b: &crate::components::Book) {
    let text = |w: &mut Writer, t: &str| {
        let v = serde_json::from_str(t).unwrap_or_else(|_| serde_json::Value::String(t.to_owned()));
        crate::text::write_component(w, &v);
    };
    let plain = |w: &mut Writer, t: &str| {
        w.string(t);
    };
    if b.written {
        write_filterable(w, &b.title, &plain);
        w.string(&b.author).var_int(b.generation);
    }
    w.var_int(b.pages.len() as i32);
    for p in &b.pages {
        write_filterable(w, p, if b.written { &text } else { &plain });
    }
    if b.written {
        w.bool(b.resolved);
    }
}

/// Значение `minecraft:container`: список optional `ItemStackTemplate`
/// (предмет, количество, компоненты); хвостовые пустые слоты не пишутся.
pub fn write_container_value(w: &mut Writer, slots: &[Slot]) {
    let len = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    w.var_int(len as i32);
    for s in &slots[..len] {
        match s {
            Some(s) if s.count > 0 => {
                w.bool(true).var_int(s.item).var_int(s.count);
                write_patch(w, s);
            }
            _ => {
                w.bool(false);
            }
        }
    }
}

/// `ItemStack.OPTIONAL_STREAM_CODEC`: количество, затем ID и патч компонентов.
pub fn write_stack(w: &mut Writer, s: Slot) {
    match s {
        Some(s) if s.count > 0 => {
            w.var_int(s.count).var_int(s.item);
            write_patch(w, &s);
        }
        _ => {
            w.var_int(0);
        }
    }
}

/// `ItemStackTemplate.STREAM_CODEC`: ID предмета, количество, патч компонентов.
pub fn write_stack_template(w: &mut Writer, s: &Stack) {
    w.var_int(s.item).var_int(s.count.max(1));
    write_patch(w, s);
}

/// `minecraft:food`: сытость, насыщение, можно есть при полной шкале.
fn read_food(r: &mut Reader) -> Result<crate::components::FoodStats> {
    Ok(crate::components::FoodStats {
        nutrition: r.var_int()?,
        saturation_bits: r.f32()?.to_bits(),
        can_always_eat: r.bool()?,
    })
}

fn write_use_cooldown(w: &mut Writer, cool: &crate::components::UseCooldown) {
    w.f32(cool.seconds());
    match cool.group.as_deref() {
        Some(group) => {
            w.bool(true).string(group);
        }
        None => {
            w.bool(false);
        }
    }
}

fn read_use_cooldown(r: &mut Reader<'_>) -> Result<crate::components::UseCooldown> {
    let seconds = r.f32()?;
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(crate::ProtocolError::BadLength(0));
    }
    let group = if r.bool()? {
        Some(r.string(32_767)?.to_owned())
    } else {
        None
    };
    Ok(crate::components::UseCooldown {
        seconds_bits: seconds.to_bits(),
        group,
    })
}

fn write_sound_holder(w: &mut Writer, name: &str) {
    if let Some(id) = crate::components::sound_id(name) {
        w.var_int(id + 1);
        return;
    }
    w.var_int(0).string(name).bool(false);
}

fn read_sound_holder(r: &mut Reader<'_>) -> Result<String> {
    let id = r.var_int()?;
    if id == 0 {
        let name = r.string(32_767)?.to_owned();
        if r.bool()? {
            let _ = r.f32()?;
        }
        return Ok(name);
    }
    Ok(crate::components::sound_name(id - 1)
        .unwrap_or(crate::components::Consumable::DEFAULT_SOUND)
        .to_owned())
}

fn write_status(w: &mut Writer, effect: &crate::components::PotionEffect) {
    w.var_int(effect.effect)
        .var_int(effect.amplifier)
        .var_int(effect.duration)
        .bool(effect.ambient)
        .bool(effect.show_particles)
        .bool(effect.show_icon)
        .bool(false);
}

fn read_status(r: &mut Reader<'_>, depth: u32) -> Result<crate::components::PotionEffect> {
    if depth > 4 {
        return Err(crate::ProtocolError::BadLength(depth as i32));
    }
    let effect = crate::components::PotionEffect {
        effect: r.var_int()?,
        amplifier: r.var_int()?,
        duration: r.var_int()?,
        ambient: r.bool()?,
        show_particles: r.bool()?,
        show_icon: r.bool()?,
    };
    if r.bool()? {
        let _ = read_status(r, depth + 1)?;
    }
    Ok(effect)
}

fn write_effect_set(w: &mut Writer, names: &[String]) {
    if names.len() == 1
        && let Some(tag) = names[0].strip_prefix('#')
    {
        w.var_int(0).string(tag);
        return;
    }
    w.var_int(names.len() as i32 + 1);
    for name in names {
        w.var_int(crate::components::effect_id(name).unwrap_or(0));
    }
}

fn read_effect_set(r: &mut Reader<'_>) -> Result<Vec<String>> {
    let marker = r.var_int()?;
    if marker == 0 {
        return Ok(vec![format!("#{}", r.string(32_767)?)]);
    }
    if !(1..=257).contains(&marker) {
        return Err(crate::ProtocolError::BadLength(marker));
    }
    let mut names = Vec::with_capacity((marker - 1) as usize);
    for _ in 0..marker - 1 {
        let id = r.var_int()?;
        names.push(crate::components::effect_name(id).unwrap_or("").to_owned());
    }
    Ok(names)
}

fn write_consume_fx(w: &mut Writer, effect: &crate::components::ConsumeFx) {
    w.var_int(i32::from(effect.kind));
    match effect.kind {
        crate::components::ConsumeFx::APPLY => {
            w.var_int(effect.apply.len() as i32);
            for status in &effect.apply {
                write_status(w, status);
            }
            w.f32(effect.probability());
        }
        crate::components::ConsumeFx::REMOVE => write_effect_set(w, &effect.remove),
        crate::components::ConsumeFx::CLEAR => {}
        crate::components::ConsumeFx::TELEPORT => {
            w.f32(effect.diameter()).bool(effect.directional);
        }
        crate::components::ConsumeFx::SOUND => {
            write_sound_holder(
                w,
                effect
                    .sound
                    .as_deref()
                    .unwrap_or(crate::components::Consumable::DEFAULT_SOUND),
            );
        }
        _ => {}
    }
}

fn read_consume_fx(r: &mut Reader<'_>) -> Result<crate::components::ConsumeFx> {
    let kind = r.var_int()?;
    if !(0..=4).contains(&kind) {
        return Err(crate::ProtocolError::BadLength(kind));
    }
    let kind = kind as u8;
    let mut effect = crate::components::ConsumeFx {
        kind,
        probability_bits: 1.0f32.to_bits(),
        apply: Vec::new(),
        remove: Vec::new(),
        sound: None,
        diameter_bits: 16.0f32.to_bits(),
        directional: true,
    };
    match kind {
        crate::components::ConsumeFx::APPLY => {
            let n = r.var_int()?;
            if !(0..=256).contains(&n) {
                return Err(crate::ProtocolError::BadLength(n));
            }
            for _ in 0..n {
                effect.apply.push(read_status(r, 0)?);
            }
            let probability = r.f32()?;
            if !probability.is_finite() {
                return Err(crate::ProtocolError::BadLength(0));
            }
            effect.probability_bits = probability.to_bits();
        }
        crate::components::ConsumeFx::REMOVE => effect.remove = read_effect_set(r)?,
        crate::components::ConsumeFx::CLEAR => {}
        crate::components::ConsumeFx::TELEPORT => {
            let diameter = r.f32()?;
            if !diameter.is_finite() || diameter <= 0.0 {
                return Err(crate::ProtocolError::BadLength(0));
            }
            effect.diameter_bits = diameter.to_bits();
            effect.directional = r.bool()?;
        }
        crate::components::ConsumeFx::SOUND => {
            let name = read_sound_holder(r)?;
            effect.sound = (name != crate::components::Consumable::DEFAULT_SOUND).then_some(name);
        }
        _ => {}
    }
    Ok(effect)
}

fn write_consumable(w: &mut Writer, item: &crate::components::Consumable) {
    w.f32(item.seconds()).var_int(i32::from(item.animation));
    write_optional_sound(w, item.sound.as_deref());
    w.bool(item.particles).var_int(item.effects.len() as i32);
    for effect in &item.effects {
        write_consume_fx(w, effect);
    }
}

fn write_death_protection(w: &mut Writer, effects: &[crate::components::ConsumeFx]) {
    w.var_int(effects.len() as i32);
    for effect in effects {
        write_consume_fx(w, effect);
    }
}

fn write_block_set(w: &mut Writer, set: &crate::components::BlockSet) {
    match set {
        crate::components::BlockSet::Tag(tag) => {
            w.var_int(0).string(tag);
        }
        crate::components::BlockSet::Blocks(blocks) => {
            w.var_int(blocks.len() as i32 + 1);
            for (name, id) in blocks {
                let id = if *id >= 0 {
                    *id
                } else {
                    crate::components::block_protocol_id(name).unwrap_or(0)
                };
                w.var_int(id);
            }
        }
    }
}

fn read_block_set(r: &mut Reader<'_>) -> Result<crate::components::BlockSet> {
    let marker = r.var_int()?;
    if marker == 0 {
        return Ok(crate::components::BlockSet::Tag(
            r.string(32_767)?.to_owned(),
        ));
    }
    if !(1..=257).contains(&marker) {
        return Err(crate::ProtocolError::BadLength(marker));
    }
    let mut blocks = Vec::with_capacity((marker - 1) as usize);
    for _ in 0..marker - 1 {
        blocks.push((String::new(), r.var_int()?));
    }
    Ok(crate::components::BlockSet::Blocks(blocks))
}

fn write_tool(w: &mut Writer, tool: &crate::components::ItemTool) {
    w.var_int(tool.rules.len() as i32);
    for rule in &tool.rules {
        write_block_set(w, &rule.blocks);
        match rule.speed_bits {
            Some(bits) => {
                w.bool(true).f32(f32::from_bits(bits));
            }
            None => {
                w.bool(false);
            }
        }
        match rule.correct {
            Some(correct) => {
                w.bool(true).bool(correct);
            }
            None => {
                w.bool(false);
            }
        }
    }
    w.f32(f32::from_bits(tool.default_speed_bits))
        .var_int(tool.damage_per_block)
        .bool(tool.creative);
}

fn write_entity_set(w: &mut Writer, set: &crate::components::BlockSet) {
    match set {
        crate::components::BlockSet::Tag(tag) => {
            w.var_int(0).string(tag);
        }
        crate::components::BlockSet::Blocks(list) => {
            w.var_int(list.len() as i32 + 1);
            for (name, id) in list {
                let id = if *id >= 0 {
                    *id
                } else {
                    crate::components::entity_type_id(name).unwrap_or(0)
                };
                w.var_int(id);
            }
        }
    }
}

fn write_equippable(w: &mut Writer, eq: &crate::components::Equippable) {
    w.var_int(i32::from(eq.slot));
    write_optional_sound(w, eq.equip_sound.as_deref());
    write_optional_string(w, eq.asset.as_deref());
    write_optional_string(w, eq.camera_overlay.as_deref());
    match &eq.allowed {
        Some(set) => {
            w.bool(true);
            write_entity_set(w, set);
        }
        None => {
            w.bool(false);
        }
    }
    w.bool(eq.dispensable)
        .bool(eq.swappable)
        .bool(eq.damage_on_hurt)
        .bool(eq.equip_on_interact)
        .bool(eq.can_be_sheared);
    write_optional_sound(w, eq.shearing_sound.as_deref());
}

/// Звук компонента с 26.4: `None` — беззвучно.
fn write_optional_sound(w: &mut Writer, name: Option<&str>) {
    w.bool(name.is_some());
    if let Some(name) = name {
        write_sound_holder(w, name);
    }
}

fn read_optional_sound(r: &mut Reader<'_>) -> Result<Option<String>> {
    Ok(if r.bool()? {
        Some(read_sound_holder(r)?)
    } else {
        None
    })
}

fn read_equippable(r: &mut Reader<'_>) -> Result<crate::components::Equippable> {
    let slot = r.var_int()?;
    if !(0..=7).contains(&slot) {
        return Err(crate::ProtocolError::BadLength(slot));
    }
    let equip_sound = read_optional_sound(r)?;
    let asset = read_optional_string(r, 32_767)?;
    let camera_overlay = read_optional_string(r, 32_767)?;
    let allowed = if r.bool()? {
        Some(read_block_set(r)?)
    } else {
        None
    };
    Ok(crate::components::Equippable {
        slot: slot as u8,
        equip_sound,
        asset,
        camera_overlay,
        allowed,
        dispensable: r.bool()?,
        swappable: r.bool()?,
        damage_on_hurt: r.bool()?,
        equip_on_interact: r.bool()?,
        can_be_sheared: r.bool()?,
        shearing_sound: read_optional_sound(r)?,
    })
}

fn read_tool(r: &mut Reader<'_>) -> Result<crate::components::ItemTool> {
    let count = r.var_int()?;
    if !(0..=256).contains(&count) {
        return Err(crate::ProtocolError::BadLength(count));
    }
    let mut rules = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let blocks = read_block_set(r)?;
        let speed_bits = if r.bool()? {
            let speed = r.f32()?;
            if !speed.is_finite() || speed < 0.0 {
                return Err(crate::ProtocolError::BadLength(0));
            }
            Some(speed.to_bits())
        } else {
            None
        };
        let correct = if r.bool()? { Some(r.bool()?) } else { None };
        rules.push(crate::components::ItemToolRule {
            blocks,
            speed_bits,
            correct,
        });
    }
    let default_speed = r.f32()?;
    if !default_speed.is_finite() || default_speed < 0.0 {
        return Err(crate::ProtocolError::BadLength(0));
    }
    let damage = r.var_int()?;
    if damage < 0 {
        return Err(crate::ProtocolError::BadLength(damage));
    }
    Ok(crate::components::ItemTool {
        default_speed_bits: default_speed.to_bits(),
        damage_per_block: damage,
        creative: r.bool()?,
        rules,
    })
}

fn read_death_protection(r: &mut Reader<'_>) -> Result<Vec<crate::components::ConsumeFx>> {
    let count = r.var_int()?;
    if !(0..=256).contains(&count) {
        return Err(crate::ProtocolError::BadLength(count));
    }
    let mut effects = Vec::with_capacity(count as usize);
    for _ in 0..count {
        effects.push(read_consume_fx(r)?);
    }
    Ok(effects)
}

fn read_consumable(r: &mut Reader<'_>) -> Result<crate::components::Consumable> {
    let seconds = r.f32()?;
    if !seconds.is_finite() || seconds < 0.0 {
        return Err(crate::ProtocolError::BadLength(0));
    }
    let animation = r.var_int()?;
    if !(0..=11).contains(&animation) {
        return Err(crate::ProtocolError::BadLength(animation));
    }
    let sound = read_optional_sound(r)?;
    let particles = r.bool()?;
    let count = r.var_int()?;
    if !(0..=256).contains(&count) {
        return Err(crate::ProtocolError::BadLength(count));
    }
    let mut effects = Vec::with_capacity(count as usize);
    for _ in 0..count {
        effects.push(read_consume_fx(r)?);
    }
    Ok(crate::components::Consumable {
        seconds_bits: seconds.to_bits(),
        animation: animation as u8,
        sound,
        particles,
        effects,
    })
}

/// Одна сделка жителя для `merchant_offers`.
#[derive(Clone, Copy, Debug)]
pub struct MerchantOffer {
    pub buy: (i32, i32),
    pub buy_b: Option<(i32, i32)>,
    /// Компоненты, которых требует каждая цена (`DataComponentExactPredicate`); 0 — любые.
    pub wants: [u32; 2],
    pub sell: Slot,
    pub out_of_stock: bool,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub price_diff: i32,
    pub price_mul: f32,
    pub demand: i32,
}

/// `ItemCost.STREAM_CODEC`: предмет, число и `DataComponentExactPredicate` —
/// добавленные компоненты патча без списка удалённых.
fn write_cost(w: &mut Writer, (item, count): (i32, i32), wants: u32) {
    w.var_int(item).var_int(count);
    let mut patch = Writer::new();
    write_patch(
        &mut patch,
        &Stack {
            item,
            count,
            damage: 0,
            extra: wants,
        },
    );
    let mut r = Reader::new(&patch.buf);
    match (r.var_int(), r.var_int()) {
        (Ok(added), Ok(0)) => {
            w.var_int(added);
            w.buf.extend_from_slice(r.remaining());
        }
        _ => {
            w.var_int(0);
        }
    }
}

/// `merchant_offers`: окно торговли и список сделок.
pub fn merchant_offers(
    id: i32,
    window: i32,
    offers: &[MerchantOffer],
    level: i32,
    xp: i32,
    show_progress: bool,
    can_restock: bool,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(window).var_int(offers.len() as i32);
    for o in offers {
        write_cost(&mut w, o.buy, o.wants[0]);
        write_stack(&mut w, o.sell);
        w.bool(o.buy_b.is_some());
        if let Some(cost) = o.buy_b {
            write_cost(&mut w, cost, o.wants[1]);
        }
        w.bool(o.out_of_stock)
            .i32(o.uses)
            .i32(o.max_uses)
            .i32(o.xp)
            .i32(o.price_diff)
            .f32(o.price_mul)
            .i32(o.demand);
    }
    w.var_int(level)
        .var_int(xp)
        .bool(show_progress)
        .bool(can_restock);
    w.buf
}

/// Патч компонентов стопки: добавленные (износ, чары, имя, описание), удалённых нет.
/// Если патч пришёл с неизвестным компонентом, он пишется байт в байт.
fn write_explosion(w: &mut Writer, ex: &crate::components::Explosion) {
    w.var_int(i32::from(ex.shape))
        .var_int(ex.colors.len() as i32);
    for &color in &ex.colors {
        w.i32(color);
    }
    w.var_int(ex.fade.len() as i32);
    for &color in &ex.fade {
        w.i32(color);
    }
    w.bool(ex.trail).bool(ex.twinkle);
}

fn read_explosion_colors(r: &mut Reader) -> Result<Vec<i32>> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut colors = Vec::with_capacity(n as usize);
    for _ in 0..n {
        colors.push(r.i32()?);
    }
    Ok(colors)
}

fn read_explosion(r: &mut Reader) -> Result<crate::components::Explosion> {
    Ok(crate::components::Explosion {
        shape: r.var_int()?.clamp(0, 4) as u8,
        colors: read_explosion_colors(r)?,
        fade: read_explosion_colors(r)?,
        trail: r.bool()?,
        twinkle: r.bool()?,
    })
}

/// `SignText.STREAM_CODEC`: четыре строки, необязательный фильтр, цвет, свечение.
fn write_sign_text(w: &mut Writer, text: &crate::components::SignText) {
    for line in sign_lines(&text.messages) {
        crate::text::write_component(w, &line);
    }
    if let Some(filtered) = &text.filtered {
        w.bool(true);
        for line in sign_lines(filtered) {
            crate::text::write_component(w, &line);
        }
    } else {
        w.bool(false);
    }
    let color = crate::components::DYE_COLORS
        .iter()
        .position(|name| *name == text.color)
        .unwrap_or(0) as i32;
    w.var_int(color).bool(text.glowing);
}

fn sign_lines(lines: &[String]) -> [serde_json::Value; 4] {
    let mut out = std::array::from_fn(|_| serde_json::Value::String(String::new()));
    for (slot, line) in out.iter_mut().zip(lines) {
        *slot =
            serde_json::from_str(line).unwrap_or_else(|_| serde_json::Value::String(line.clone()));
    }
    out
}

fn read_sign_text(r: &mut Reader) -> Result<crate::components::SignText> {
    let mut messages = Vec::with_capacity(4);
    for _ in 0..4 {
        messages.push(crate::text::read_component(r)?.to_string());
    }
    let filtered = if r.bool()? {
        let mut lines = Vec::with_capacity(4);
        for _ in 0..4 {
            lines.push(crate::text::read_component(r)?.to_string());
        }
        Some(lines)
    } else {
        None
    };
    let color_id = r.var_int()?;
    let color = crate::components::DYE_COLORS
        .get(usize::try_from(color_id).unwrap_or(0))
        .copied()
        .unwrap_or("white")
        .to_owned();
    Ok(crate::components::SignText {
        messages,
        filtered,
        color,
        glowing: r.bool()?,
    })
}

/// Все прямые блоки уже имеют протокольный id, иначе клиент получил бы дырявый набор.
fn adventure_ready(pred: &crate::components::AdventurePredicate) -> bool {
    pred.predicates.iter().all(|expect| match &expect.blocks {
        Some(crate::components::BlockSet::Blocks(blocks)) => blocks
            .iter()
            .all(|(name, id)| *id >= 0 || crate::components::block_protocol_id(name).is_some()),
        _ => true,
    })
}

fn write_adventure(w: &mut Writer, pred: &crate::components::AdventurePredicate) {
    w.var_int(pred.predicates.len() as i32);
    for expect in &pred.predicates {
        match &expect.blocks {
            None => {
                w.bool(false);
            }
            Some(crate::components::BlockSet::Tag(tag)) => {
                w.bool(true).var_int(0).string(tag);
            }
            Some(crate::components::BlockSet::Blocks(blocks)) => {
                w.bool(true).var_int(blocks.len() as i32 + 1);
                for (name, id) in blocks {
                    let id = if *id >= 0 {
                        *id
                    } else {
                        crate::components::block_protocol_id(name).unwrap_or(0)
                    };
                    w.var_int(id);
                }
            }
        }
        if expect.state.is_empty() {
            w.bool(false);
        } else {
            w.bool(true).var_int(expect.state.len() as i32);
            for (key, expect) in &expect.state {
                w.string(key);
                match expect {
                    crate::components::StateExpect::Exact(value) => {
                        w.bool(true).string(value);
                    }
                    crate::components::StateExpect::Range(min, max) => {
                        w.bool(false);
                        write_optional_string(w, min.as_deref());
                        write_optional_string(w, max.as_deref());
                    }
                }
            }
        }
        // NBT нет. Пустые `DataComponentMatchers`: точный список и частичная карта.
        w.bool(false).var_int(0).var_int(0);
    }
}

fn read_adventure(r: &mut Reader<'_>) -> Result<crate::components::AdventurePredicate> {
    let n = r.var_int()?;
    if !(1..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut predicates = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let blocks = if r.bool()? {
            let marker = r.var_int()?;
            if marker == 0 {
                Some(crate::components::BlockSet::Tag(
                    r.string(32_767)?.to_owned(),
                ))
            } else if (1..=257).contains(&marker) {
                let mut blocks = Vec::with_capacity((marker - 1) as usize);
                for _ in 0..marker - 1 {
                    blocks.push((String::new(), r.var_int()?));
                }
                Some(crate::components::BlockSet::Blocks(blocks))
            } else {
                return Err(crate::ProtocolError::BadLength(marker));
            }
        } else {
            None
        };
        let state = if r.bool()? {
            let count = r.var_int()?;
            if !(0..=64).contains(&count) {
                return Err(crate::ProtocolError::BadLength(count));
            }
            let mut pairs = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let key = r.string(64)?.to_owned();
                let expect = if r.bool()? {
                    crate::components::StateExpect::Exact(r.string(64)?.to_owned())
                } else {
                    let min = read_optional_string(r, 64)?;
                    let max = read_optional_string(r, 64)?;
                    crate::components::StateExpect::Range(min, max)
                };
                pairs.push((key, expect));
            }
            pairs
        } else {
            Vec::new()
        };
        if r.bool()? {
            return Err(crate::ProtocolError::BadLength(1));
        }
        let exact = r.var_int()?;
        let partial = r.var_int()?;
        if exact != 0 || partial != 0 {
            return Err(crate::ProtocolError::BadLength(exact.max(partial)));
        }
        predicates.push(crate::components::BlockExpect { blocks, state });
    }
    Ok(crate::components::AdventurePredicate { predicates })
}

fn write_patch(w: &mut Writer, s: &Stack) {
    use crate::components::{
        CHARGED_PROJECTILES_COMPONENT, CONTAINER_COMPONENT, CUSTOM_NAME_COMPONENT,
        ENCHANTMENTS_COMPONENT, LORE_COMPONENT, STORED_ENCHANTMENTS_COMPONENT, get, id_of,
    };
    let e = get(s.extra);
    if let Some(raw) = &e.raw {
        let trim_id = id_of(&crate::components::TRIM_COMPONENT);
        let banner_id = id_of(&crate::components::BANNER_PATTERNS_COMPONENT);
        let base_id = id_of(&crate::components::BASE_COLOR_COMPONENT);
        let trim = e.trim.filter(|_| trim_id >= 0);
        let banner =
            (!e.banner_patterns.is_empty() && banner_id >= 0).then_some(&e.banner_patterns);
        let base = e.base_color.filter(|_| base_id >= 0);
        let bed = e
            .block_entity_data
            .as_ref()
            .filter(|_| id_of(&crate::components::BLOCK_ENTITY_DATA_COMPONENT) >= 0);
        let ent = e
            .entity_data
            .as_ref()
            .filter(|_| id_of(&crate::components::ENTITY_DATA_COMPONENT) >= 0);
        if trim.is_some() || banner.is_some() || base.is_some() || bed.is_some() || ent.is_some() {
            let mut r = Reader::new(raw);
            if let (Ok(added), Ok(removed)) = (r.var_int(), r.var_int())
                && added >= 0
                && removed >= 0
            {
                let mut tail = raw.len() - r.remaining().len();
                let mut skipped = 0;
                // Серверные компоненты в сыром патче всегда впереди неизвестного хвоста.
                while skipped < added {
                    let mut probe = Reader::new(&raw[tail..]);
                    let Ok(kind) = probe.var_int() else { break };
                    if kind == trim_id && trim.is_some() {
                        if probe.var_int().is_err() || probe.var_int().is_err() {
                            break;
                        }
                    } else if kind == banner_id && banner.is_some() {
                        let Ok(n) = probe.var_int() else { break };
                        if !(0..=256).contains(&n) {
                            break;
                        }
                        let mut ok = true;
                        for _ in 0..n {
                            if probe.var_int().is_err() || probe.var_int().is_err() {
                                ok = false;
                                break;
                            }
                        }
                        if !ok {
                            break;
                        }
                    } else if kind == base_id && base.is_some() {
                        if probe.var_int().is_err() {
                            break;
                        }
                    } else {
                        break;
                    }
                    tail = raw.len() - probe.remaining().len();
                    skipped += 1;
                }
                w.var_int(
                    added - skipped
                        + i32::from(trim.is_some())
                        + i32::from(banner.is_some())
                        + i32::from(base.is_some())
                        + i32::from(bed.is_some())
                        + i32::from(ent.is_some()),
                )
                .var_int(removed);
                if let Some((material, pattern)) = trim {
                    w.var_int(trim_id)
                        .var_int(material.saturating_add(1))
                        .var_int(pattern.saturating_add(1));
                }
                if let Some(layers) = banner {
                    w.var_int(banner_id).var_int(layers.len() as i32);
                    for &(pattern, color) in layers {
                        w.var_int(pattern.saturating_add(1)).var_int(color);
                    }
                }
                if let Some(color) = base {
                    w.var_int(base_id).var_int(color);
                }
                if let Some(bed) = bed {
                    w.var_int(id_of(&crate::components::BLOCK_ENTITY_DATA_COMPONENT))
                        .var_int(bed.kind);
                    w.buf.extend_from_slice(&bed.tag);
                }
                if let Some(ent) = ent {
                    w.var_int(id_of(&crate::components::ENTITY_DATA_COMPONENT))
                        .var_int(ent.kind);
                    w.buf.extend_from_slice(&ent.tag);
                }
                w.buf.extend_from_slice(&raw[tail..]);
                return;
            }
        }
        w.buf.extend_from_slice(raw);
        return;
    }
    let damage = id_of(&DAMAGE_COMPONENT);
    let (ench, name, lore) = (
        id_of(&ENCHANTMENTS_COMPONENT),
        id_of(&CUSTOM_NAME_COMPONENT),
        id_of(&LORE_COMPONENT),
    );
    let parts = [
        s.damage > 0 && damage >= 0,
        !e.enchantments.is_empty() && ench >= 0,
        e.custom_name.is_some() && name >= 0,
        !e.lore.is_empty() && lore >= 0,
        !e.stored.is_empty() && id_of(&STORED_ENCHANTMENTS_COMPONENT) >= 0,
        e.custom_data.is_some() && id_of(&crate::components::CUSTOM_DATA_COMPONENT) >= 0,
        !e.charged.is_empty() && id_of(&CHARGED_PROJECTILES_COMPONENT) >= 0,
        e.repair_cost > 0 && id_of(&crate::components::REPAIR_COST_COMPONENT) >= 0,
        e.trim.is_some() && id_of(&crate::components::TRIM_COMPONENT) >= 0,
        !e.banner_patterns.is_empty() && id_of(&crate::components::BANNER_PATTERNS_COMPONENT) >= 0,
        e.map_id.is_some() && id_of(&crate::components::MAP_ID_COMPONENT) >= 0,
        e.map_post_processing.is_some()
            && id_of(&crate::components::MAP_POST_PROCESSING_COMPONENT) >= 0,
        e.book.is_some() && book_id(e.book.as_ref()) >= 0,
        !e.container.is_empty() && id_of(&CONTAINER_COMPONENT) >= 0,
        e.dyed_color.is_some() && id_of(&crate::components::DYED_COLOR_COMPONENT) >= 0,
        e.item_name.is_some() && id_of(&crate::components::ITEM_NAME_COMPONENT) >= 0,
        e.item_model.is_some() && id_of(&crate::components::ITEM_MODEL_COMPONENT) >= 0,
        e.tooltip_style.is_some() && id_of(&crate::components::TOOLTIP_STYLE_COMPONENT) >= 0,
        (e.hide_tooltip || e.keep_long_lines || !e.hidden_components.is_empty())
            && id_of(&crate::components::TOOLTIP_DISPLAY_COMPONENT) >= 0,
        e.glint_override.is_some() && id_of(&crate::components::GLINT_OVERRIDE_COMPONENT) >= 0,
        (e.potion.is_some()
            || !e.potion_effects.is_empty()
            || e.potion_color.is_some()
            || e.potion_name.is_some())
            && id_of(&crate::components::POTION_CONTENTS_COMPONENT) >= 0,
        e.fireworks.is_some() && id_of(&crate::components::FIREWORKS_COMPONENT) >= 0,
        e.instrument.is_some() && id_of(&crate::components::INSTRUMENT_COMPONENT) >= 0,
        e.custom_model_data.is_some()
            && id_of(&crate::components::CUSTOM_MODEL_DATA_COMPONENT) >= 0,
        e.unbreakable && id_of(&crate::components::UNBREAKABLE_COMPONENT) >= 0,
        e.base_color.is_some() && id_of(&crate::components::BASE_COLOR_COMPONENT) >= 0,
        e.note_block_sound.is_some() && id_of(&crate::components::NOTE_BLOCK_SOUND_COMPONENT) >= 0,
        e.rarity.is_some() && id_of(&crate::components::RARITY_COMPONENT) >= 0,
        e.block_entity_data.is_some()
            && id_of(&crate::components::BLOCK_ENTITY_DATA_COMPONENT) >= 0,
        e.entity_data.is_some() && id_of(&crate::components::ENTITY_DATA_COMPONENT) >= 0,
        !e.suspicious.is_empty()
            && id_of(&crate::components::SUSPICIOUS_STEW_EFFECTS_COMPONENT) >= 0,
        e.attribute_modifiers
            .iter()
            .any(|modifier| crate::components::attribute_id(&modifier.attribute).is_some())
            && id_of(&crate::components::ATTRIBUTE_MODIFIERS_COMPONENT) >= 0,
        e.container_loot
            .as_deref()
            .is_some_and(|loot| seeded_loot(loot).is_some())
            && id_of(&crate::components::CONTAINER_LOOT_COMPONENT) >= 0,
        e.ominous_amplifier.is_some()
            && id_of(&crate::components::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT) >= 0,
        e.block_state.is_some() && id_of(&crate::components::BLOCK_STATE_COMPONENT) >= 0,
        !e.bees.is_empty() && id_of(&crate::components::BEES_COMPONENT) >= 0,
        e.explosion.is_some() && id_of(&crate::components::FIREWORK_EXPLOSION_COMPONENT) >= 0,
        e.sign_front.is_some() && id_of(&crate::components::SIGN_TEXT_FRONT_COMPONENT) >= 0,
        e.sign_back.is_some() && id_of(&crate::components::SIGN_TEXT_BACK_COMPONENT) >= 0,
        !e.bundle.is_empty() && id_of(&crate::components::BUNDLE_CONTENTS_COMPONENT) >= 0,
        !e.recipes.is_empty() && id_of(&crate::components::RECIPES_COMPONENT) >= 0,
        e.profile.is_some() && id_of(&crate::components::PROFILE_COMPONENT) >= 0,
        e.pot_decorations
            .is_some_and(|sides| sides.iter().any(Option::is_some))
            && id_of(&crate::components::POT_DECORATIONS_COMPONENT) >= 0,
        e.can_place_on.as_ref().is_some_and(adventure_ready)
            && id_of(&crate::components::CAN_PLACE_ON_COMPONENT) >= 0,
        e.can_break.as_ref().is_some_and(adventure_ready)
            && id_of(&crate::components::CAN_BREAK_COMPONENT) >= 0,
        e.use_remainder.is_some() && id_of(&crate::components::USE_REMAINDER_COMPONENT) >= 0,
        e.food.is_some() && id_of(&crate::components::FOOD_COMPONENT) >= 0,
        e.consumable.is_some() && id_of(&crate::components::CONSUMABLE_COMPONENT) >= 0,
        e.use_cooldown.is_some() && id_of(&crate::components::USE_COOLDOWN_COMPONENT) >= 0,
        e.death_protection.is_some() && id_of(&crate::components::DEATH_PROTECTION_COMPONENT) >= 0,
        e.tool.is_some() && id_of(&crate::components::TOOL_COMPONENT) >= 0,
        e.equippable.is_some() && id_of(&crate::components::EQUIPABLE_COMPONENT) >= 0,
        e.sulfur_content.is_some() && id_of(&crate::components::SULFUR_CUBE_CONTENT_COMPONENT) >= 0,
        e.bucket_entity.is_some() && id_of(&crate::components::BUCKET_ENTITY_DATA_COMPONENT) >= 0,
    ];

    let extra = component_values(&e);
    let removed: Vec<i32> = e
        .removed
        .iter()
        .filter_map(|name| crate::components::component_type_id(name))
        .collect();
    w.var_int(
        parts.iter().filter(|&&p| p).count() as i32
            + extra.len() as i32
            + e.raw_tail.as_ref().map_or(0, |tail| tail.added),
    )
    .var_int(removed.len() as i32);
    if parts[0] {
        w.var_int(damage).var_int(s.damage);
    }
    if parts[1] {
        w.var_int(ench).var_int(e.enchantments.len() as i32);
        for &(id, lvl) in &e.enchantments {
            w.var_int(id).var_int(lvl);
        }
    }
    let json = |t: &str| {
        serde_json::from_str(t).unwrap_or_else(|_| serde_json::Value::String(t.to_owned()))
    };
    if let (true, Some(n)) = (parts[2], &e.custom_name) {
        w.var_int(name);
        crate::text::write_component(w, &json(n));
    }
    if parts[4] {
        w.var_int(id_of(&STORED_ENCHANTMENTS_COMPONENT))
            .var_int(e.stored.len() as i32);
        for &(id, lvl) in &e.stored {
            w.var_int(id).var_int(lvl);
        }
    }
    if parts[3] {
        w.var_int(lore).var_int(e.lore.len() as i32);
        for l in &e.lore {
            crate::text::write_component(w, &json(l));
        }
    }
    if let (true, Some(nbt)) = (parts[5], &e.custom_data) {
        w.var_int(id_of(&crate::components::CUSTOM_DATA_COMPONENT));
        w.buf.extend_from_slice(nbt);
    }
    if parts[6] {
        w.var_int(id_of(&CHARGED_PROJECTILES_COMPONENT))
            .var_int(e.charged.len() as i32);
        for st in &e.charged {
            write_stack_template(w, st);
        }
    }
    if parts[7] {
        w.var_int(id_of(&crate::components::REPAIR_COST_COMPONENT))
            .var_int(e.repair_cost);
    }
    if let (true, Some((material, pattern))) = (parts[8], e.trim) {
        w.var_int(id_of(&crate::components::TRIM_COMPONENT))
            .var_int(material.saturating_add(1))
            .var_int(pattern.saturating_add(1));
    }
    if parts[9] {
        w.var_int(id_of(&crate::components::BANNER_PATTERNS_COMPONENT))
            .var_int(e.banner_patterns.len() as i32);
        for &(pattern, color) in &e.banner_patterns {
            w.var_int(pattern.saturating_add(1)).var_int(color);
        }
    }
    if let (true, Some(id)) = (parts[10], e.map_id) {
        w.var_int(id_of(&crate::components::MAP_ID_COMPONENT))
            .var_int(id);
    }
    if let (true, Some(p)) = (parts[11], e.map_post_processing) {
        w.var_int(id_of(&crate::components::MAP_POST_PROCESSING_COMPONENT))
            .var_int(i32::from(p));
    }
    if let (true, Some(book)) = (parts[12], &e.book) {
        w.var_int(book_id(Some(book)));
        write_book(w, book);
    }
    if parts[13] {
        w.var_int(id_of(&CONTAINER_COMPONENT));
        write_container_value(w, &e.container);
    }
    if let (true, Some(color)) = (parts[14], e.dyed_color) {
        w.var_int(id_of(&crate::components::DYED_COLOR_COMPONENT))
            .i32(color);
    }

    if let (true, Some(n)) = (parts[15], &e.item_name) {
        w.var_int(id_of(&crate::components::ITEM_NAME_COMPONENT));
        crate::text::write_component(w, &json(n));
    }
    if let (true, Some(m)) = (parts[16], &e.item_model) {
        w.var_int(id_of(&crate::components::ITEM_MODEL_COMPONENT))
            .string(m);
    }
    if let (true, Some(t)) = (parts[17], &e.tooltip_style) {
        w.var_int(id_of(&crate::components::TOOLTIP_STYLE_COMPONENT))
            .string(t);
    }
    if parts[18] {
        // `TooltipDisplay`: перенос строк, скрытие подсказки и id типов,
        // которые она не показывает.
        w.var_int(id_of(&crate::components::TOOLTIP_DISPLAY_COMPONENT))
            .bool(!e.keep_long_lines)
            .bool(e.hide_tooltip)
            .var_int(e.hidden_components.len() as i32);
        for id in &e.hidden_components {
            w.var_int(*id);
        }
    }
    if let (true, Some(v)) = (parts[19], e.glint_override) {
        w.var_int(id_of(&crate::components::GLINT_OVERRIDE_COMPONENT))
            .bool(v);
    }
    if parts[20] {
        // PotionContents: зелье, свой цвет, свои эффекты, без своего имени.
        w.var_int(id_of(&crate::components::POTION_CONTENTS_COMPONENT));
        match e.potion {
            Some(potion) => {
                w.bool(true).var_int(potion);
            }
            None => {
                w.bool(false);
            }
        }
        match e.potion_color {
            Some(color) => {
                w.bool(true).i32(color);
            }
            None => {
                w.bool(false);
            }
        }
        w.var_int(e.potion_effects.len() as i32);
        for effect in &e.potion_effects {
            w.var_int(effect.effect)
                .var_int(effect.amplifier)
                .var_int(effect.duration)
                .bool(effect.ambient)
                .bool(effect.show_particles)
                .bool(effect.show_icon)
                .bool(false);
        }
        write_optional_string(w, e.potion_name.as_deref());
    }
    if let (true, Some(fw)) = (parts[21], &e.fireworks) {
        w.var_int(id_of(&crate::components::FIREWORKS_COMPONENT))
            .var_int(fw.flight)
            .var_int(fw.explosions.len() as i32);
        for ex in &fw.explosions {
            write_explosion(w, ex);
        }
    }
    if let (true, Some(ex)) = (parts[36], &e.explosion) {
        w.var_int(id_of(&crate::components::FIREWORK_EXPLOSION_COMPONENT));
        write_explosion(w, ex);
    }
    if let (true, Some(text)) = (parts[37], &e.sign_front) {
        w.var_int(id_of(&crate::components::SIGN_TEXT_FRONT_COMPONENT));
        write_sign_text(w, text);
    }
    if let (true, Some(text)) = (parts[38], &e.sign_back) {
        w.var_int(id_of(&crate::components::SIGN_TEXT_BACK_COMPONENT));
        write_sign_text(w, text);
    }
    if parts[39] {
        w.var_int(id_of(&crate::components::BUNDLE_CONTENTS_COMPONENT));
        write_bundle_contents(w, &e.bundle);
    }
    if parts[40] {
        w.var_int(id_of(&crate::components::RECIPES_COMPONENT));
        write_recipe_list(w, &e.recipes);
    }
    if let (true, Some(profile)) = (parts[41], &e.profile) {
        w.var_int(id_of(&crate::components::PROFILE_COMPONENT));
        write_profile(w, profile);
    }
    if let (true, Some(sides)) = (parts[42], e.pot_decorations.as_ref()) {
        w.var_int(id_of(&crate::components::POT_DECORATIONS_COMPONENT));
        write_pot_decorations(w, sides);
    }
    if let (true, Some(pred)) = (parts[43], e.can_place_on.as_ref()) {
        w.var_int(id_of(&crate::components::CAN_PLACE_ON_COMPONENT));
        write_adventure(w, pred);
    }
    if let (true, Some(pred)) = (parts[44], e.can_break.as_ref()) {
        w.var_int(id_of(&crate::components::CAN_BREAK_COMPONENT));
        write_adventure(w, pred);
    }
    if let (true, Some(rest)) = (parts[45], e.use_remainder) {
        w.var_int(id_of(&crate::components::USE_REMAINDER_COMPONENT));
        write_stack_template(w, &rest);
    }
    if let (true, Some(food)) = (parts[46], e.food) {
        w.var_int(id_of(&crate::components::FOOD_COMPONENT))
            .var_int(food.nutrition)
            .f32(food.saturation())
            .bool(food.can_always_eat);
    }
    if let (true, Some(item)) = (parts[47], e.consumable.as_ref()) {
        w.var_int(id_of(&crate::components::CONSUMABLE_COMPONENT));
        write_consumable(w, item);
    }
    if let (true, Some(cool)) = (parts[48], e.use_cooldown.as_ref()) {
        w.var_int(id_of(&crate::components::USE_COOLDOWN_COMPONENT));
        write_use_cooldown(w, cool);
    }
    if let (true, Some(effects)) = (parts[49], e.death_protection.as_ref()) {
        w.var_int(id_of(&crate::components::DEATH_PROTECTION_COMPONENT));
        write_death_protection(w, effects);
    }
    if let (true, Some(tool)) = (parts[50], e.tool.as_ref()) {
        w.var_int(id_of(&crate::components::TOOL_COMPONENT));
        write_tool(w, tool);
    }
    if let (true, Some(eq)) = (parts[51], e.equippable.as_ref()) {
        w.var_int(id_of(&crate::components::EQUIPABLE_COMPONENT));
        write_equippable(w, eq);
    }
    if let (true, Some(body)) = (parts[52], e.sulfur_content.as_ref()) {
        w.var_int(id_of(&crate::components::SULFUR_CUBE_CONTENT_COMPONENT));
        write_stack_template(w, body);
    }
    if let (true, Some(nbt)) = (parts[53], e.bucket_entity.as_ref()) {
        w.var_int(id_of(&crate::components::BUCKET_ENTITY_DATA_COMPONENT));
        w.buf.extend_from_slice(nbt);
    }
    if let (true, Some(instrument)) = (parts[22], e.instrument) {
        w.var_int(id_of(&crate::components::INSTRUMENT_COMPONENT))
            .var_int(instrument + 1);
    }
    if let (true, Some(cmd)) = (parts[23], &e.custom_model_data) {
        // CustomModelData: floats, flags, strings, colors (каждый список с длиной).
        w.var_int(id_of(&crate::components::CUSTOM_MODEL_DATA_COMPONENT))
            .var_int(cmd.floats.len() as i32);
        for bits in &cmd.floats {
            w.f32(f32::from_bits(*bits));
        }
        w.var_int(cmd.flags.len() as i32);
        for flag in &cmd.flags {
            w.bool(*flag);
        }
        w.var_int(cmd.strings.len() as i32);
        for text in &cmd.strings {
            w.string(text);
        }
        w.var_int(cmd.colors.len() as i32);
        for color in &cmd.colors {
            w.i32(*color);
        }
    }
    if parts[24] {
        // Unbreakable — unit-компонент: только тип, без данных.
        w.var_int(id_of(&crate::components::UNBREAKABLE_COMPONENT));
    }
    if let (true, Some(color)) = (parts[25], e.base_color) {
        w.var_int(id_of(&crate::components::BASE_COLOR_COMPONENT))
            .var_int(color);
    }
    if let (true, Some(sound)) = (parts[26], &e.note_block_sound) {
        w.var_int(id_of(&crate::components::NOTE_BLOCK_SOUND_COMPONENT))
            .string(sound);
    }
    if let (true, Some(rarity)) = (parts[27], e.rarity) {
        w.var_int(id_of(&crate::components::RARITY_COMPONENT))
            .var_int(i32::from(rarity));
    }
    if let (true, Some(data)) = (parts[28], &e.block_entity_data) {
        w.var_int(id_of(&crate::components::BLOCK_ENTITY_DATA_COMPONENT))
            .var_int(data.kind);
        w.buf.extend_from_slice(&data.tag);
    }
    if let (true, Some(data)) = (parts[29], &e.entity_data) {
        w.var_int(id_of(&crate::components::ENTITY_DATA_COMPONENT))
            .var_int(data.kind);
        w.buf.extend_from_slice(&data.tag);
    }
    if parts[30] {
        // `SuspiciousStewEffects`: список `{effect: Holder<MobEffect>, duration}`.
        w.var_int(id_of(&crate::components::SUSPICIOUS_STEW_EFFECTS_COMPONENT))
            .var_int(e.suspicious.len() as i32);
        for effect in &e.suspicious {
            w.var_int(effect.effect).var_int(effect.duration);
        }
    }
    if parts[31] {
        write_attribute_modifiers(w, &e.attribute_modifiers);
    }
    if parts[32]
        && let Some(loot) = e.container_loot.as_deref()
        && let Some((table, seed)) = seeded_loot(loot)
    {
        w.var_int(id_of(&crate::components::CONTAINER_LOOT_COMPONENT));
        write_loot_tag(w, &table, seed);
    }
    if let (true, Some(amp)) = (parts[33], e.ominous_amplifier) {
        w.var_int(id_of(
            &crate::components::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT,
        ))
        .var_int(amp.clamp(0, 4));
    }
    if let (true, Some(pairs)) = (parts[34], &e.block_state) {
        // `BlockItemStateProperties`: число пар, затем имя и значение строками.
        w.var_int(id_of(&crate::components::BLOCK_STATE_COMPONENT))
            .var_int(pairs.len() as i32);
        for (key, value) in pairs {
            w.string(key).string(value);
        }
    }
    if parts[35] {
        // `Bees`: число жильцов, у каждого compound `entity_data` и два VarInt.
        w.var_int(id_of(&crate::components::BEES_COMPONENT))
            .var_int(e.bees.len() as i32);
        for bee in &e.bees {
            w.var_int(bee.kind);
            w.buf.extend_from_slice(&bee.entity);
            w.var_int(bee.ticks_in_hive).var_int(bee.min_ticks_in_hive);
        }
    }
    for (kind, body) in extra {
        w.var_int(kind);
        w.buf.extend_from_slice(&body);
    }
    if let Some(tail) = &e.raw_tail {
        w.buf.extend_from_slice(&tail.bytes);
    }
    for kind in removed {
        w.var_int(kind);
    }
}

/// Простые компоненты: номер типа и тело. Неизвестный реестру — не пишется.
fn component_values(e: &crate::components::Extra) -> Vec<(i32, Vec<u8>)> {
    use crate::components as c;
    let mut out = Vec::new();
    let mut put = |component: &std::sync::atomic::AtomicI32, body: Writer| {
        let kind = c::id_of(component);
        if kind >= 0 {
            out.push((kind, body.buf));
        }
    };
    let int = |v: i32| {
        let mut w = Writer::new();
        w.var_int(v);
        w
    };
    if let Some(v) = e.max_stack_size {
        put(&c::MAX_STACK_SIZE_COMPONENT, int(v));
    }
    if let Some(v) = e.max_damage {
        put(&c::MAX_DAMAGE_COMPONENT, int(v));
    }
    if let Some(v) = e.enchantable {
        put(&c::ENCHANTABLE_COMPONENT, int(v));
    }
    if e.glider {
        put(&c::GLIDER_COMPONENT, Writer::new());
    }
    if let Some(types) = &e.damage_resistant {
        // `HolderSet`: 0 и тег, иначе число + 1 и id.
        let mut w = Writer::new();
        let ids: Option<Vec<i32>> = types.iter().map(|n| c::damage_type_id(n)).collect();
        match (types.first().and_then(|t| t.strip_prefix('#')), ids) {
            (Some(tag), _) if types.len() == 1 => {
                w.var_int(0).string(tag);
                put(&c::DAMAGE_RESISTANT_COMPONENT, w);
            }
            (_, Some(ids)) => {
                w.var_int(ids.len() as i32 + 1);
                for id in ids {
                    w.var_int(id);
                }
                put(&c::DAMAGE_RESISTANT_COMPONENT, w);
            }
            _ => {}
        }
    }
    if let Some(song) = e.jukebox_playable.as_deref().and_then(c::jukebox_song_id) {
        put(&c::JUKEBOX_PLAYABLE_COMPONENT, int(song + 1));
    }
    if let Some(lodestone) = &e.lodestone {
        let mut w = Writer::new();
        match &lodestone.target {
            Some((dimension, [x, y, z])) => {
                let packed = ((i64::from(*x) & 0x3FF_FFFF) << 38)
                    | ((i64::from(*z) & 0x3FF_FFFF) << 12)
                    | (i64::from(*y) & 0xFFF);
                w.bool(true).string(dimension).i64(packed);
            }
            None => {
                w.bool(false);
            }
        }
        w.bool(lodestone.tracked);
        put(&c::LODESTONE_TRACKER_COMPONENT, w);
    }
    out.extend(e.wire.iter().cloned());
    out
}

/// Читает компонент, которому не нужно особое обращение. `false` — не наш.
fn read_component_value(
    kind: i32,
    r: &mut Reader,
    e: &mut crate::components::Extra,
    depth: u8,
) -> Result<bool> {
    use crate::components as c;
    let is = |component: &std::sync::atomic::AtomicI32| c::id_of(component) == kind;
    if kind < 0 {
        return Ok(false);
    }
    let count = |n: i32| {
        if (0..=256).contains(&n) {
            Ok(n)
        } else {
            Err(crate::ProtocolError::BadLength(n))
        }
    };
    if is(&c::MAX_STACK_SIZE_COMPONENT) {
        e.max_stack_size = Some(r.var_int()?.clamp(1, 99));
    } else if is(&c::MAX_DAMAGE_COMPONENT) {
        e.max_damage = Some(r.var_int()?.max(1));
    } else if is(&c::ENCHANTABLE_COMPONENT) {
        e.enchantable = Some(r.var_int()?.max(1));
    } else if is(&c::GLIDER_COMPONENT) {
        e.glider = true;
    } else if is(&c::DAMAGE_RESISTANT_COMPONENT) {
        let marker = r.var_int()?;
        e.damage_resistant = if marker == 0 {
            Some(vec![format!("#{}", r.string(32767)?)])
        } else {
            let mut names = Vec::new();
            for _ in 0..count(marker - 1)? {
                if let Some(name) = c::damage_type_name(r.var_int()?) {
                    names.push(name.to_owned());
                }
            }
            Some(names)
        };
    } else if is(&c::JUKEBOX_PLAYABLE_COMPONENT) {
        let id = r.var_int()?;
        // 0 — песня прямо в предмете: не разбираем.
        let name = c::jukebox_song_name(id - 1).ok_or(crate::ProtocolError::BadLength(id))?;
        e.jukebox_playable = Some(name.to_owned());
    } else if is(&c::LODESTONE_TRACKER_COMPONENT) {
        let target = if r.bool()? {
            let dimension = r.string(32767)?.to_owned();
            let v = r.i64()?;
            Some((
                dimension,
                [
                    (v >> 38) as i32,
                    (v << 52 >> 52) as i32,
                    (v << 26 >> 38) as i32,
                ],
            ))
        } else {
            None
        };
        e.lodestone = Some(c::Lodestone {
            target,
            tracked: r.bool()?,
        });
    } else if is(&c::CONTAINER_COMPONENT) {
        e.container = read_container_value(r, depth)?;
    } else if is(&c::CUSTOM_DATA_COMPONENT) {
        e.custom_data = Some(read_network_compound(r)?);
    } else if is(&c::ITEM_NAME_COMPONENT) {
        e.item_name = Some(crate::text::read_component(r)?.to_string());
    } else if is(&c::ITEM_MODEL_COMPONENT) {
        e.item_model = Some(r.string(32767)?.to_owned());
    } else if is(&c::TOOLTIP_STYLE_COMPONENT) {
        e.tooltip_style = Some(r.string(32767)?.to_owned());
    } else if is(&c::GLINT_OVERRIDE_COMPONENT) {
        e.glint_override = Some(r.bool()?);
    } else if is(&c::DYED_COLOR_COMPONENT) {
        e.dyed_color = Some(r.i32()?);
    } else if is(&c::INSTRUMENT_COMPONENT) {
        let id = r.var_int()?;
        if id <= 0 {
            return Err(crate::ProtocolError::BadLength(id));
        }
        e.instrument = Some(id - 1);
    } else if is(&c::POTION_CONTENTS_COMPONENT) {
        e.potion = if r.bool()? { Some(r.var_int()?) } else { None };
        e.potion_color = if r.bool()? { Some(r.i32()?) } else { None };
        for _ in 0..count(r.var_int()?)? {
            e.potion_effects.push(read_status(r, 0)?);
        }
        e.potion_name = if r.bool()? {
            Some(r.string(32767)?.to_owned())
        } else {
            None
        };
    } else if is(&c::SUSPICIOUS_STEW_EFFECTS_COMPONENT) {
        for _ in 0..count(r.var_int()?)? {
            e.suspicious.push(c::PotionEffect {
                effect: r.var_int()?,
                duration: r.var_int()?,
                amplifier: 0,
                ambient: false,
                show_particles: true,
                show_icon: true,
            });
        }
    } else if is(&c::ATTRIBUTE_MODIFIERS_COMPONENT) {
        const SLOTS: [&str; 11] = [
            "any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor", "body",
            "saddle",
        ];
        for _ in 0..count(r.var_int()?)? {
            let attribute = r.var_int()?;
            let id = r.string(32767)?.to_owned();
            let amount_bits = r.f64()?.to_bits();
            let operation = match r.var_int()? {
                1 => "add_multiplied_base",
                2 => "add_multiplied_total",
                _ => "add_value",
            };
            let slot = SLOTS
                .get(r.var_int()? as usize)
                .filter(|s| **s != "any")
                .map(|s| (*s).to_owned());
            // Показ в подсказке: 2 несёт свой текст.
            let display = match r.var_int()? {
                1 => c::ModifierDisplay::Hidden,
                2 => c::ModifierDisplay::Override(crate::text::read_component(r)?.to_string()),
                _ => c::ModifierDisplay::Default,
            };
            if let Some(attribute) = c::attribute_name(attribute) {
                e.attribute_modifiers.push(c::AttributeModifier {
                    attribute: attribute.to_owned(),
                    id,
                    amount_bits,
                    operation: operation.to_owned(),
                    slot,
                    display,
                });
            }
        }
    } else if is(&c::CONTAINER_LOOT_COMPONENT) {
        e.container_loot = Some(read_loot_tag(r)?);
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// `SeededContainerLoot` сетевым NBT: `{loot_table, seed}`.
fn write_loot_tag(w: &mut Writer, table: &str, seed: i64) {
    let text = |w: &mut Writer, s: &str| {
        w.buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
        w.buf.extend_from_slice(s.as_bytes());
    };
    w.u8(10).u8(8);
    text(w, "loot_table");
    text(w, table);
    if seed != 0 {
        w.u8(4);
        text(w, "seed");
        w.i64(seed);
    }
    w.u8(0);
}

/// Обратно в SNBT, как хранит сервер.
fn read_loot_tag(r: &mut Reader) -> Result<String> {
    let bytes = read_network_compound(r)?;
    let mut rest = &bytes[1..];
    let (mut table, mut seed) = (String::new(), 0i64);
    loop {
        let kind = take_u8(&mut rest)?;
        if kind == 0 {
            break;
        }
        let n = nbt_len_u16(&mut rest)?;
        let name = take_bytes(&mut rest, n)?;
        match (name, kind) {
            (b"loot_table", 8) => {
                let n = nbt_len_u16(&mut rest)?;
                table = String::from_utf8_lossy(take_bytes(&mut rest, n)?).into_owned();
            }
            (b"seed", 4) => {
                let mut b = [0; 8];
                b.copy_from_slice(take_bytes(&mut rest, 8)?);
                seed = i64::from_be_bytes(b);
            }
            _ => skip_nbt_payload(&mut rest, kind, 1)?,
        }
    }
    let table = table.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(loot_snbt(&table, seed))
}

fn nbt_len_u16(r: &mut &[u8]) -> Result<usize> {
    let b = take_bytes(r, 2)?;
    Ok(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

/// `ItemAttributeModifiers`: атрибут, модификатор, слот и показ по умолчанию.
fn write_attribute_modifiers(w: &mut Writer, modifiers: &[crate::components::AttributeModifier]) {
    use crate::components::ModifierDisplay;
    let resolved: Vec<_> = modifiers
        .iter()
        .filter_map(|modifier| {
            crate::components::attribute_id(&modifier.attribute)
                .map(|attribute| (attribute, modifier))
        })
        .collect();
    w.var_int(crate::components::id_of(
        &crate::components::ATTRIBUTE_MODIFIERS_COMPONENT,
    ))
    .var_int(resolved.len() as i32);
    for (attribute, modifier) in resolved {
        w.var_int(attribute)
            .string(&modifier.id)
            .f64(f64::from_bits(modifier.amount_bits))
            .var_int(attribute_operation(&modifier.operation))
            .var_int(equipment_slot_group(modifier.slot.as_deref()));
        match &modifier.display {
            ModifierDisplay::Default => {
                w.var_int(0);
            }
            ModifierDisplay::Hidden => {
                w.var_int(1);
            }
            ModifierDisplay::Override(text) => {
                w.var_int(2);
                let text = serde_json::from_str(text).unwrap_or_else(|_| text.as_str().into());
                crate::text::write_component(w, &text);
            }
        }
    }
}

fn attribute_operation(name: &str) -> i32 {
    match name {
        "add_multiplied_base" => 1,
        "add_multiplied_total" => 2,
        _ => 0,
    }
}

/// `EquipmentSlotGroup`: `any` — 0, дальше руки, броня, тело и седло.
fn equipment_slot_group(slot: Option<&str>) -> i32 {
    match slot {
        None | Some("any") => 0,
        Some("mainhand") => 1,
        Some("offhand") => 2,
        Some("hand") => 3,
        Some("feet") => 4,
        Some("legs") => 5,
        Some("chest") => 6,
        Some("head") => 7,
        Some("armor") => 8,
        Some("body") => 9,
        Some("saddle") => 10,
        Some(_) => 0,
    }
}

/// Канонический SNBT `container_loot`; непонятный текст не меняется.
pub(crate) fn canon_container_loot(snbt: &mut String) {
    if let Some((table, seed)) = seeded_loot(snbt) {
        *snbt = loot_snbt(&table, seed);
    }
}

fn loot_snbt(table: &str, seed: i64) -> String {
    if seed == 0 {
        format!("{{loot_table:\"{table}\"}}")
    } else {
        format!("{{loot_table:\"{table}\",seed:{seed}L}}")
    }
}

/// `{loot_table:"…",seed:N}` из командного SNBT.
fn seeded_loot(snbt: &str) -> Option<(String, i64)> {
    let rest = snbt.split_once("loot_table:")?.1.trim_start();
    let table = if let Some(body) = rest.strip_prefix('"') {
        body.split('"').next()?.to_owned()
    } else {
        rest.split([',', '}']).next()?.to_owned()
    };
    if table.is_empty() {
        return None;
    }
    // Ключ, а не «…seed:» внутри имени таблицы.
    let seed = snbt
        .split_once(",seed:")
        .or_else(|| snbt.split_once("{seed:"))
        .map(|(_, tail)| {
            tail.trim_start()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect::<String>()
                .parse()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    Some((table, seed))
}

/// Номер компонента книги в реестре; -1 — нет книги или реестр не задан.
fn book_id(book: Option<&crate::components::Book>) -> i32 {
    use crate::components::{
        WRITABLE_BOOK_CONTENT_COMPONENT, WRITTEN_BOOK_CONTENT_COMPONENT, id_of,
    };
    match book {
        Some(b) if b.written => id_of(&WRITTEN_BOOK_CONTENT_COMPONENT),
        Some(_) => id_of(&WRITABLE_BOOK_CONTENT_COMPONENT),
        None => -1,
    }
}

/// Читает `ItemStack` с компонентами: износ, чары, имя и описание.
/// Неизвестный компонент (состав зелья и т. п.) сохраняется сырым патчем целиком.
/// Стопка с таким патчем должна быть последним полем пакета: хвост не разбирается.
pub fn read_stack(r: &mut Reader) -> Result<Slot> {
    read_stack_at(r, 0)
}

/// Предел вложенности стопок (`charged_projectiles` внутри `charged_projectiles`).
/// У ванили арбалет в арбалете не бывает; без предела клиент цепочкой в сотню
/// тысяч уровней переполнял стек, а `panic = "abort"` ронял сервер.
const MAX_STACK_DEPTH: u8 = 4;

fn read_stack_at(r: &mut Reader, depth: u8) -> Result<Slot> {
    if depth > MAX_STACK_DEPTH {
        return Err(crate::ProtocolError::BadLength(i32::from(depth)));
    }
    let count = r.var_int()?;
    if count <= 0 {
        return Ok(None);
    }
    let item = r.var_int()?;
    read_stack_tail(r, item, count.min(99), depth)
}

/// `ItemStackTemplate`: `item`, `count`, затем тот же patch компонентов.
/// Используется содержимым `minecraft:container`.
pub fn read_stack_template(r: &mut Reader, depth: u8) -> Result<Slot> {
    if depth > MAX_STACK_DEPTH {
        return Err(crate::ProtocolError::BadLength(i32::from(depth)));
    }
    let item = r.var_int()?;
    let count = r.var_int()?;
    if count <= 0 {
        return Ok(None);
    }
    read_stack_tail(r, item, count.min(99), depth)
}

/// `BundleContents`: список `ItemStackTemplate`, без выбранного индекса.
fn write_bundle_contents(w: &mut Writer, items: &[Stack]) {
    let n = items.len().min(256);
    w.var_int(n as i32);
    for stack in items.iter().take(n) {
        write_stack_template(w, stack);
    }
}

/// `minecraft:recipes`: длина и идентификаторы рецептов.
/// `ResolvableProfile`: полное имя+uuid (флаг 1) или неполный профиль (флаг 0), затем заплатка скина.
/// `PotDecorations`: четыре необязательных `ItemStackTemplate` (back, left, right, front).
fn write_pot_decorations(w: &mut Writer, sides: &[Option<i32>; 4]) {
    for side in sides {
        match side.filter(|id| *id > 0) {
            Some(item) => {
                w.bool(true).var_int(item).var_int(1).var_int(0).var_int(0);
            }
            None => {
                w.bool(false);
            }
        }
    }
}

fn read_optional_template(r: &mut Reader) -> Result<Option<i32>> {
    if !r.bool()? {
        return Ok(None);
    }
    let item = r.var_int()?;
    let _count = r.var_int()?;
    let added = r.var_int()?;
    let removed = r.var_int()?;
    if added != 0 || removed != 0 {
        return Err(crate::ProtocolError::BadLength(added));
    }
    Ok((item > 0).then_some(item))
}

fn read_pot_decorations(r: &mut Reader) -> Result<Option<[Option<i32>; 4]>> {
    let mut sides = [None; 4];
    for side in &mut sides {
        *side = read_optional_template(r)?;
    }
    Ok(sides.iter().any(Option::is_some).then_some(sides))
}

/// `ResolvableProfile.STREAM_CODEC`.
pub(crate) fn write_profile(w: &mut Writer, profile: &crate::components::ItemProfile) {
    if let (Some(name), Some(id)) = (&profile.name, profile.id) {
        w.bool(true).uuid(id).string(name);
    } else {
        w.bool(false);
        write_optional_string(w, profile.name.as_deref());
        match profile.id {
            Some(id) => {
                w.bool(true).uuid(id);
            }
            None => {
                w.bool(false);
            }
        }
    }
    write_profile_properties(w, &profile.properties);
    write_optional_string(w, profile.texture.as_deref());
    write_optional_string(w, profile.cape.as_deref());
    write_optional_string(w, profile.elytra.as_deref());
    match profile.slim {
        Some(slim) => {
            w.bool(true).bool(slim);
        }
        None => {
            w.bool(false);
        }
    }
}

fn write_optional_string(w: &mut Writer, value: Option<&str>) {
    match value {
        Some(value) => {
            w.bool(true).string(value);
        }
        None => {
            w.bool(false);
        }
    }
}

fn write_profile_properties(w: &mut Writer, properties: &[crate::components::ProfileProperty]) {
    let n = properties.len().min(16);
    w.var_int(n as i32);
    for property in properties.iter().take(n) {
        w.string(&property.name).string(&property.value);
        match &property.signature {
            Some(signature) => {
                w.bool(true).string(signature);
            }
            None => {
                w.bool(false);
            }
        }
    }
}

fn read_profile(r: &mut Reader) -> Result<crate::components::ItemProfile> {
    let full = r.bool()?;
    let (name, id) = if full {
        let id = r.uuid()?;
        let name = r.string(16)?.to_owned();
        (Some(name), Some(id))
    } else {
        let name = read_optional_string(r, 16)?;
        let id = if r.bool()? { Some(r.uuid()?) } else { None };
        (name, id)
    };
    Ok(crate::components::ItemProfile {
        name,
        id,
        properties: read_profile_properties(r)?,
        texture: read_optional_string(r, 32767)?,
        cape: read_optional_string(r, 32767)?,
        elytra: read_optional_string(r, 32767)?,
        slim: if r.bool()? { Some(r.bool()?) } else { None },
    })
}

fn read_optional_string(r: &mut Reader, max: usize) -> Result<Option<String>> {
    if r.bool()? {
        Ok(Some(r.string(max)?.to_owned()))
    } else {
        Ok(None)
    }
}

fn read_profile_properties(r: &mut Reader) -> Result<Vec<crate::components::ProfileProperty>> {
    let n = r.var_int()?;
    if !(0..=16).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut properties = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let name = r.string(64)?.to_owned();
        let value = r.string(32767)?.to_owned();
        let signature = read_optional_string(r, 1024)?;
        properties.push(crate::components::ProfileProperty {
            name,
            value,
            signature,
        });
    }
    Ok(properties)
}

/// У `recipes` нет своего сетевого кодека: это NBT-список строк.
fn write_recipe_list(w: &mut Writer, recipes: &[String]) {
    let n = recipes.len().min(256);
    w.u8(9).u8(8).i32(n as i32);
    for id in recipes.iter().take(n) {
        w.buf.extend_from_slice(&(id.len() as u16).to_be_bytes());
        w.buf.extend_from_slice(id.as_bytes());
    }
}

fn read_recipe_list(r: &mut Reader) -> Result<Vec<String>> {
    let (tag, element) = (r.u8()?, r.u8()?);
    let n = r.i32()?;
    // Пустой список ваниль пишет с типом элемента «конец».
    if tag != 9 || !(element == 8 || n == 0) || !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let b = r.bytes(2)?;
        let len = usize::from(u16::from_be_bytes([b[0], b[1]]));
        out.push(String::from_utf8_lossy(r.bytes(len)?).into_owned());
    }
    Ok(out)
}

fn read_bundle_contents(r: &mut Reader, depth: u8) -> Result<Vec<Stack>> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        if let Some(stack) = read_stack_template(r, depth + 1)? {
            out.push(stack);
        }
    }
    Ok(out)
}

/// Значение `minecraft:container`: список optional `ItemStackTemplate`.
pub fn read_container_value(r: &mut Reader, depth: u8) -> Result<Vec<Slot>> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        if !r.bool()? {
            out.push(None);
            continue;
        }
        out.push(read_stack_template(r, depth + 1)?);
    }
    Ok(out)
}

fn model_list_len(r: &mut Reader) -> Result<i32> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    Ok(n)
}

/// `minecraft:custom_model_data`: floats, flags, strings, colors.
/// Пустые списки — компонента нет. Целый `floats[0]` — старый `ItemMeta`.
fn read_custom_model_data(r: &mut Reader) -> Result<Option<crate::components::CustomModelData>> {
    let mut floats = Vec::new();
    for _ in 0..model_list_len(r)? {
        floats.push(r.f32()?.to_bits());
    }
    let mut flags = Vec::new();
    for _ in 0..model_list_len(r)? {
        flags.push(r.bool()?);
    }
    let mut strings = Vec::new();
    for _ in 0..model_list_len(r)? {
        strings.push(r.string(32767)?.to_owned());
    }
    let mut colors = Vec::new();
    for _ in 0..model_list_len(r)? {
        colors.push(r.i32()?);
    }
    let data = crate::components::CustomModelData {
        floats,
        flags,
        strings,
        colors,
    };
    Ok((!data.is_empty()).then_some(data))
}

/// `BlockItemStateProperties`: VarInt длины и пары строк.
fn read_block_state_component(r: &mut Reader) -> Result<Option<Vec<(String, String)>>> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut pairs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        pairs.push((r.string(32767)?.to_owned(), r.string(32767)?.to_owned()));
    }
    Ok(crate::components::block_state_pairs(pairs))
}

/// `Bees`: число жильцов, затем у каждого сетевой compound и два VarInt.
fn read_tooltip_display(r: &mut Reader) -> Result<(bool, bool, Vec<i32>)> {
    let split = r.bool()?;
    let hide = r.bool()?;
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut ids = Vec::with_capacity(n as usize);
    for _ in 0..n {
        ids.push(r.var_int()?);
    }
    Ok((!split, hide, crate::components::hidden_component_ids(ids)))
}

fn read_bees_component(r: &mut Reader) -> Result<Vec<crate::components::HiveBee>> {
    let n = r.var_int()?;
    if !(0..=256).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut bees = Vec::with_capacity(n as usize);
    for _ in 0..n {
        bees.push(crate::components::HiveBee {
            kind: r.var_int()?,
            entity: read_network_compound(r)?,
            ticks_in_hive: r.var_int()?,
            min_ticks_in_hive: r.var_int()?,
        });
    }
    Ok(bees)
}

/// Сетевой NBT без имени корня: байт `10` и тело compound. Возвращает эти байты.
fn read_network_compound(r: &mut Reader) -> Result<Vec<u8>> {
    let all = r.remaining();
    let mut rest = all;
    skip_network_compound(&mut rest)?;
    let used = all.len() - rest.len();
    Ok(r.bytes(used)?.to_vec())
}

fn skip_network_compound(r: &mut &[u8]) -> Result<()> {
    if take_u8(r)? != 10 {
        return Err(crate::ProtocolError::BadLength(10));
    }
    skip_compound_body(r, 0)
}

fn skip_compound_body(r: &mut &[u8], depth: u8) -> Result<()> {
    if depth > 32 {
        return Err(crate::ProtocolError::BadLength(i32::from(depth)));
    }
    loop {
        let id = take_u8(r)?;
        if id == 0 {
            return Ok(());
        }
        skip_nbt_string(r)?;
        skip_nbt_payload(r, id, depth)?;
    }
}

fn skip_nbt_payload(r: &mut &[u8], id: u8, depth: u8) -> Result<()> {
    match id {
        1 => {
            take_bytes(r, 1)?;
        }
        2 => {
            take_bytes(r, 2)?;
        }
        3 | 5 => {
            take_bytes(r, 4)?;
        }
        4 | 6 => {
            take_bytes(r, 8)?;
        }
        7 => {
            let n = nbt_len(r)?;
            take_bytes(r, n)?;
        }
        8 => skip_nbt_string(r)?,
        9 => {
            let elem = take_u8(r)?;
            let n = nbt_len(r)?;
            if elem == 0 {
                if n != 0 {
                    return Err(crate::ProtocolError::BadLength(n as i32));
                }
            } else {
                for _ in 0..n {
                    skip_nbt_payload(r, elem, depth + 1)?;
                }
            }
        }
        10 => skip_compound_body(r, depth + 1)?,
        11 => {
            let n = nbt_len(r)?;
            take_bytes(r, n.saturating_mul(4))?;
        }
        12 => {
            let n = nbt_len(r)?;
            take_bytes(r, n.saturating_mul(8))?;
        }
        _ => return Err(crate::ProtocolError::BadLength(i32::from(id))),
    }
    Ok(())
}

fn nbt_len(r: &mut &[u8]) -> Result<usize> {
    let n = i32::from_be_bytes(take_bytes(r, 4)?.try_into().expect("4"));
    if !(0..=1_000_000).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    Ok(n as usize)
}

fn skip_nbt_string(r: &mut &[u8]) -> Result<()> {
    let n = u16::from_be_bytes(take_bytes(r, 2)?.try_into().expect("2"));
    take_bytes(r, usize::from(n))?;
    Ok(())
}

fn take_u8(r: &mut &[u8]) -> Result<u8> {
    Ok(take_bytes(r, 1)?[0])
}

fn take_bytes<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if r.len() < n {
        return Err(crate::ProtocolError::Eof);
    }
    let (head, tail) = r.split_at(n);
    *r = tail;
    Ok(head)
}

fn read_stack_tail(r: &mut Reader, item: i32, count: i32, depth: u8) -> Result<Slot> {
    use crate::components::{
        CHARGED_PROJECTILES_COMPONENT, CUSTOM_NAME_COMPONENT, ENCHANTMENTS_COMPONENT, Extra,
        LORE_COMPONENT, STORED_ENCHANTMENTS_COMPONENT, id_of, intern,
    };
    let mut s = Stack::new(item, count);
    let mut e = Extra::default();
    let patch = r.remaining().to_vec();
    let added = r.var_int()?;
    let removed = r.var_int()?;
    if !(0..=256).contains(&added) || !(0..=256).contains(&removed) {
        return Err(crate::ProtocolError::BadLength(added));
    }
    let mut known = true;
    for i in 0..added {
        let start = patch.len() - r.remaining().len();
        let t = r.var_int()?;
        if t == id_of(&DAMAGE_COMPONENT) {
            s.damage = r.var_int()?.max(0);
        } else if t == id_of(&ENCHANTMENTS_COMPONENT) {
            for _ in 0..r.var_int()?.clamp(0, 256) {
                e.enchantments.push((r.var_int()?, r.var_int()?));
            }
        } else if t == id_of(&CUSTOM_NAME_COMPONENT) {
            e.custom_name = Some(crate::text::read_component(r)?.to_string());
        } else if t == id_of(&crate::components::REPAIR_COST_COMPONENT) {
            e.repair_cost = r.var_int()?.max(0);
        } else if t == id_of(&crate::components::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT) {
            e.ominous_amplifier = Some(r.var_int()?.clamp(0, 4));
        } else if t == id_of(&crate::components::BLOCK_STATE_COMPONENT) {
            e.block_state = read_block_state_component(r)?;
        } else if t == id_of(&crate::components::BEES_COMPONENT) {
            e.bees = read_bees_component(r)?;
        } else if t == id_of(&crate::components::TOOLTIP_DISPLAY_COMPONENT) {
            let (keep, hide, hidden) = read_tooltip_display(r)?;
            e.keep_long_lines = keep;
            e.hide_tooltip = hide;
            e.hidden_components = hidden;
        } else if t == id_of(&crate::components::MAP_ID_COMPONENT) {
            e.map_id = Some(r.var_int()?);
        } else if t == id_of(&crate::components::MAP_POST_PROCESSING_COMPONENT) {
            e.map_post_processing = Some(r.var_int()?.clamp(0, 1) as u8);
        } else if t == id_of(&crate::components::TRIM_COMPONENT) {
            let material = r.var_int()?;
            let pattern = r.var_int()?;
            if material > 0 && pattern > 0 {
                e.trim = Some((material - 1, pattern - 1));
            }
        } else if t == id_of(&crate::components::BANNER_PATTERNS_COMPONENT) {
            for _ in 0..r.var_int()?.clamp(0, 256) {
                let pattern = r.var_int()?;
                let color = r.var_int()?;
                if pattern > 0 && (0..16).contains(&color) {
                    e.banner_patterns.push((pattern - 1, color));
                }
            }
        } else if t == id_of(&crate::components::BASE_COLOR_COMPONENT) {
            let color = r.var_int()?;
            if (0..16).contains(&color) {
                e.base_color = Some(color);
            }
        } else if t == id_of(&crate::components::NOTE_BLOCK_SOUND_COMPONENT) {
            e.note_block_sound = Some(r.string(32767)?.to_owned());
        } else if t == id_of(&crate::components::RARITY_COMPONENT) {
            e.rarity = Some(r.var_int()?.clamp(0, 3) as u8);
        } else if t == id_of(&crate::components::WRITTEN_BOOK_CONTENT_COMPONENT)
            || t == id_of(&crate::components::WRITABLE_BOOK_CONTENT_COMPONENT)
        {
            let written = t == id_of(&crate::components::WRITTEN_BOOK_CONTENT_COMPONENT);
            let start = r.remaining().to_vec();
            match read_book(r, written) {
                Ok(book) => {
                    e.book_pages = Some(book.page_count());
                    e.book = Some(book);
                }
                // Не разобрали — патч целиком сырым, как раньше.
                Err(_) => {
                    e.book_pages = book_page_count(t, &start);
                    known = false;
                    break;
                }
            }
        } else if t == id_of(&STORED_ENCHANTMENTS_COMPONENT) {
            for _ in 0..r.var_int()?.clamp(0, 256) {
                e.stored.push((r.var_int()?, r.var_int()?));
            }
        } else if t == id_of(&LORE_COMPONENT) {
            for _ in 0..r.var_int()?.clamp(0, 256) {
                e.lore.push(crate::text::read_component(r)?.to_string());
            }
        } else if id_of(&CHARGED_PROJECTILES_COMPONENT) >= 0
            && t == id_of(&CHARGED_PROJECTILES_COMPONENT)
        {
            for _ in 0..r.var_int()?.clamp(0, 16) {
                if let Some(st) = read_stack_template(r, depth + 1)? {
                    e.charged.push(st);
                }
            }
        } else if t == id_of(&crate::components::FIREWORKS_COMPONENT) {
            let flight = r.var_int()?;
            let n = r.var_int()?;
            if !(0..=256).contains(&n) {
                return Err(crate::ProtocolError::BadLength(n));
            }
            let mut explosions = Vec::with_capacity(n as usize);
            for _ in 0..n {
                explosions.push(read_explosion(r)?);
            }
            e.fireworks = Some(crate::components::Fireworks { flight, explosions });
        } else if t == id_of(&crate::components::FIREWORK_EXPLOSION_COMPONENT) {
            e.explosion = Some(read_explosion(r)?);
        } else if t == id_of(&crate::components::SIGN_TEXT_FRONT_COMPONENT) {
            e.sign_front = Some(read_sign_text(r)?);
        } else if t == id_of(&crate::components::SIGN_TEXT_BACK_COMPONENT) {
            e.sign_back = Some(read_sign_text(r)?);
        } else if id_of(&crate::components::BUNDLE_CONTENTS_COMPONENT) >= 0
            && t == id_of(&crate::components::BUNDLE_CONTENTS_COMPONENT)
        {
            e.bundle = read_bundle_contents(r, depth)?;
            e.bundle_selected = -1;
        } else if id_of(&crate::components::RECIPES_COMPONENT) >= 0
            && t == id_of(&crate::components::RECIPES_COMPONENT)
        {
            e.recipes = read_recipe_list(r)?;
        } else if id_of(&crate::components::PROFILE_COMPONENT) >= 0
            && t == id_of(&crate::components::PROFILE_COMPONENT)
        {
            e.profile = Some(read_profile(r)?);
        } else if id_of(&crate::components::POT_DECORATIONS_COMPONENT) >= 0
            && t == id_of(&crate::components::POT_DECORATIONS_COMPONENT)
        {
            e.pot_decorations = read_pot_decorations(r)?;
        } else if id_of(&crate::components::CAN_PLACE_ON_COMPONENT) >= 0
            && t == id_of(&crate::components::CAN_PLACE_ON_COMPONENT)
        {
            e.can_place_on = Some(read_adventure(r)?);
        } else if id_of(&crate::components::CAN_BREAK_COMPONENT) >= 0
            && t == id_of(&crate::components::CAN_BREAK_COMPONENT)
        {
            e.can_break = Some(read_adventure(r)?);
        } else if id_of(&crate::components::USE_REMAINDER_COMPONENT) >= 0
            && t == id_of(&crate::components::USE_REMAINDER_COMPONENT)
        {
            e.use_remainder = read_stack_template(r, depth + 1)?;
        } else if id_of(&crate::components::FOOD_COMPONENT) >= 0
            && t == id_of(&crate::components::FOOD_COMPONENT)
        {
            e.food = Some(read_food(r)?);
        } else if id_of(&crate::components::CONSUMABLE_COMPONENT) >= 0
            && t == id_of(&crate::components::CONSUMABLE_COMPONENT)
        {
            e.consumable = Some(read_consumable(r)?);
        } else if id_of(&crate::components::USE_COOLDOWN_COMPONENT) >= 0
            && t == id_of(&crate::components::USE_COOLDOWN_COMPONENT)
        {
            e.use_cooldown = Some(read_use_cooldown(r)?);
        } else if id_of(&crate::components::DEATH_PROTECTION_COMPONENT) >= 0
            && t == id_of(&crate::components::DEATH_PROTECTION_COMPONENT)
        {
            e.death_protection = Some(read_death_protection(r)?);
        } else if id_of(&crate::components::TOOL_COMPONENT) >= 0
            && t == id_of(&crate::components::TOOL_COMPONENT)
        {
            e.tool = Some(read_tool(r)?);
        } else if id_of(&crate::components::EQUIPABLE_COMPONENT) >= 0
            && t == id_of(&crate::components::EQUIPABLE_COMPONENT)
        {
            e.equippable = Some(read_equippable(r)?);
        } else if id_of(&crate::components::SULFUR_CUBE_CONTENT_COMPONENT) >= 0
            && t == id_of(&crate::components::SULFUR_CUBE_CONTENT_COMPONENT)
        {
            e.sulfur_content = read_stack_template(r, depth + 1)?;
        } else if id_of(&crate::components::BUCKET_ENTITY_DATA_COMPONENT) >= 0
            && t == id_of(&crate::components::BUCKET_ENTITY_DATA_COMPONENT)
        {
            e.bucket_entity = Some(read_network_compound(r)?);
        } else if t == id_of(&crate::components::CUSTOM_MODEL_DATA_COMPONENT) {
            e.custom_model_data = read_custom_model_data(r)?;
        } else if t == id_of(&crate::components::UNBREAKABLE_COMPONENT) {
            e.unbreakable = true;
        } else if !read_component_value(t, r, &mut e, depth)? {
            // Неизвестный компонент: сохраняем хвост, чтобы известные поля
            // (книгу) можно было переписать, не теряя его. Удалённые
            // компоненты лежат после добавленных, поэтому хвост берём только
            // при `removed == 0`.
            if removed == 0 {
                e.raw_tail = Some(crate::components::RawTail {
                    bytes: patch[start..].to_vec(),
                    added: added - i,
                });
            }
            known = false;
            break;
        }
    }
    if known {
        for _ in 0..removed {
            if let Some(name) = crate::components::component_type_name(r.var_int()?) {
                e.removed.push(name.to_owned());
            }
        }
    } else if e.raw_tail.is_none() && !patch.is_empty() {
        e.raw = Some(patch);
    }
    s.extra = intern(e);
    Ok(Some(s))
}

/// `HashedStack`: есть ли предмет, ID, количество, хэши компонентов.
fn read_hashed_stack(r: &mut Reader) -> Result<Slot> {
    if !r.bool()? {
        return Ok(None);
    }
    let item = r.var_int()?;
    let count = r.var_int()?;
    // Добавленные компоненты: (тип, хэш int), удалённые: типы.
    // Предел не даёт клиенту крутить цикл до конца 8-МиБ пакета.
    let added = r.var_int()?;
    if !(0..=256).contains(&added) {
        return Err(crate::ProtocolError::BadLength(added));
    }
    for _ in 0..added {
        r.var_int()?;
        r.bytes(4)?;
    }
    let removed = r.var_int()?;
    if !(0..=256).contains(&removed) {
        return Err(crate::ProtocolError::BadLength(removed));
    }
    for _ in 0..removed {
        r.var_int()?;
    }
    Ok((count > 0).then_some(Stack::new(item, count)))
}

/// Окно инвентаря игрока.
pub const PLAYER_WINDOW: i32 = 0;

/// `ClientboundOpenScreenPacket`: номер окна, тип меню (`menu`) и заголовок.
pub fn open_screen(id: i32, window: i32, menu: i32, title: &serde_json::Value) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(window).var_int(menu);
    crate::text::write_component(&mut w, title);
    w.buf
}

/// `ClientboundMountScreenOpenPacket`: окно верхового животного (лошадь, осёл,
/// лама). Число колонок задаёт высоту сундучного инвентаря (3 ряда). Номер
/// сущности здесь — целый `int`, а не `VarInt`.
pub fn mount_screen_open(id: i32, window: i32, columns: i32, entity_id: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(window)
        .var_int(columns)
        .i32(entity_id);
    w.buf
}

/// `ClientboundContainerClosePacket`.
pub fn container_close(id: i32, window: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(window);
    w.buf
}

pub fn container_set_content(
    id: i32,
    window: i32,
    state: i32,
    slots: &[Slot],
    carried: Slot,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(window)
        .var_int(state)
        .var_int(slots.len() as i32);
    for s in slots {
        write_stack(&mut w, *s);
    }
    write_stack(&mut w, carried);
    w.buf
}

/// `ClientboundUpdateMobEffectPacket`: флаги 1 — фоновый, 2 — частицы, 4 — значок.
pub fn update_mob_effect(
    id: i32,
    entity: i32,
    effect: i32,
    amplifier: i32,
    duration: i32,
    flags: u8,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity)
        .var_int(effect)
        .var_int(amplifier)
        .var_int(duration)
        .u8(flags);
    w.buf
}

/// `ClientboundUpdateAttributesPacket` для одного атрибута: база и модификаторы
/// `(идентификатор, величина, операция)`; операции: 0 прибавить, 1 × базу, 2 × итог.
pub fn update_attribute(
    id: i32,
    entity: i32,
    attribute: i32,
    base: f64,
    modifiers: &[(String, f64, i32)],
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity)
        .var_int(1)
        .var_int(attribute)
        .f64(base);
    w.var_int(modifiers.len() as i32);
    for (name, amount, op) in modifiers {
        w.string(name).f64(*amount).var_int(*op);
    }
    w.buf
}

/// `ClientboundRemoveMobEffectPacket`.
pub fn remove_mob_effect(id: i32, entity: i32, effect: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity).var_int(effect);
    w.buf
}

/// `ClientboundContainerSetDataPacket`: свойство окна (прогресс печи).
pub fn container_set_data(id: i32, window: i32, property: i16, value: i16) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(window)
        .u16(property as u16)
        .u16(value as u16);
    w.buf
}

pub fn container_set_slot(id: i32, window: i32, state: i32, slot: i16, stack: Slot) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(window)
        .var_int(state)
        .u16(slot as u16);
    write_stack(&mut w, stack);
    w.buf
}

/// `ClientboundSetPlayerInventoryPacket`: слот инвентаря Bukkit, без окна.
pub fn set_player_inventory(id: i32, slot: i32, stack: Slot) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(slot);
    write_stack(&mut w, stack);
    w.buf
}

/// `ServerboundContainerClickPacket` после ID. Клиент присылает итог клика:
/// изменённые слоты и предмет на курсоре.
#[derive(Clone, Debug, PartialEq)]
pub struct ContainerClick {
    pub window: i32,
    pub state: i32,
    pub slot: i16,
    pub button: i8,
    /// `ContainerInput`: 0 PICKUP, 1 QUICK_MOVE, 2 SWAP, 3 CLONE, 4 THROW, 5 QUICK_CRAFT, 6 PICKUP_ALL.
    pub mode: i32,
    pub changed: Vec<(i16, Slot)>,
    pub carried: Slot,
}

/// Предел изменённых слотов в одном клике (как в ванилле).
const MAX_CHANGED: i32 = 128;

pub fn read_container_click(r: &mut Reader) -> Result<ContainerClick> {
    let window = r.var_int()?;
    let state = r.var_int()?;
    let slot = r.u16()? as i16;
    let button = r.u8()? as i8;
    let mode = r.var_int()?;
    let n = r.var_int()?;
    if !(0..=MAX_CHANGED).contains(&n) {
        return Err(crate::ProtocolError::BadLength(n));
    }
    let mut changed = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let s = r.u16()? as i16;
        changed.push((s, read_hashed_stack(r)?));
    }
    let carried = read_hashed_stack(r)?;
    Ok(ContainerClick {
        window,
        state,
        slot,
        button,
        mode,
        changed,
        carried,
    })
}

/// `ServerboundSetCreativeModeSlotPacket`: слот и стопка.
///
/// В отличие от клиентских пакетов, здесь `DataComponentPatch.DELIMITED_STREAM_CODEC`:
/// у каждого добавленного компонента перед данными стоит длина. Её снимаем, иначе
/// при отдаче инвентаря клиент читает длину как состав зелья и показывает пустое.
pub fn read_creative_slot(r: &mut Reader) -> Result<(i16, Slot)> {
    let slot = r.u16()? as i16;
    Ok((slot, read_untrusted_stack(r)?))
}

/// Стопка из креатива: патч с длиной у каждого компонента → обычный патч для ответа клиенту.
fn read_untrusted_stack(r: &mut Reader) -> Result<Slot> {
    use crate::components::{
        CHARGED_PROJECTILES_COMPONENT, CUSTOM_NAME_COMPONENT, ENCHANTMENTS_COMPONENT, Extra,
        LORE_COMPONENT, STORED_ENCHANTMENTS_COMPONENT, id_of, intern,
    };
    let count = r.var_int()?;
    if count <= 0 {
        return Ok(None);
    }
    let item = r.var_int()?;
    let mut s = Stack::new(item, count);
    let mut e = Extra::default();
    let added = r.var_int()?;
    let removed = r.var_int()?;
    if !(0..=256).contains(&added) || !(0..=256).contains(&removed) {
        return Err(crate::ProtocolError::BadLength(added));
    }
    let mut patch = Writer::new();
    let mut known = true;
    let mut raw_added = 0;
    for _ in 0..added {
        let kind = r.var_int()?;
        let len = r.var_int()?;
        if !(0..=1 << 20).contains(&len) {
            return Err(crate::ProtocolError::BadLength(len));
        }
        let payload = r.bytes(len as usize)?;
        let bed_kind = id_of(&crate::components::BLOCK_ENTITY_DATA_COMPONENT);
        let block_entity = bed_kind >= 0 && kind == bed_kind;
        let ent_kind = id_of(&crate::components::ENTITY_DATA_COMPONENT);
        let entity = ent_kind >= 0 && kind == ent_kind;
        if !block_entity
            && !entity
            && kind != id_of(&crate::components::TRIM_COMPONENT)
            && kind != id_of(&crate::components::BANNER_PATTERNS_COMPONENT)
            && kind != id_of(&crate::components::BASE_COLOR_COMPONENT)
            && kind != id_of(&crate::components::NOTE_BLOCK_SOUND_COMPONENT)
            && kind != id_of(&crate::components::RARITY_COMPONENT)
        {
            raw_added += 1;
            patch.var_int(kind);
            patch.buf.extend_from_slice(payload);
        }
        let mut body = Reader::new(payload);
        if block_entity {
            if let Ok(block_kind) = body.var_int() {
                e.block_entity_data = Some(crate::components::BlockEntityData {
                    kind: block_kind,
                    tag: body.remaining().to_vec(),
                });
            }
        } else if entity {
            if let Ok(entity_kind) = body.var_int() {
                e.entity_data = Some(crate::components::BlockEntityData {
                    kind: entity_kind,
                    tag: body.remaining().to_vec(),
                });
            }
        } else if kind == id_of(&DAMAGE_COMPONENT)
            && let Ok(d) = body.var_int()
        {
            s.damage = d.max(0);
        } else if kind == id_of(&ENCHANTMENTS_COMPONENT)
            && let Ok(n) = body.var_int()
        {
            for _ in 0..n.clamp(0, 256) {
                let Ok(id) = body.var_int() else { break };
                let Ok(lvl) = body.var_int() else { break };
                e.enchantments.push((id, lvl));
            }
        } else if kind == id_of(&STORED_ENCHANTMENTS_COMPONENT)
            && let Ok(n) = body.var_int()
        {
            for _ in 0..n.clamp(0, 256) {
                let Ok(id) = body.var_int() else { break };
                let Ok(lvl) = body.var_int() else { break };
                e.stored.push((id, lvl));
            }
        } else if kind == id_of(&CUSTOM_NAME_COMPONENT)
            && let Ok(text) = crate::text::read_component(&mut body)
        {
            e.custom_name = Some(text.to_string());
        } else if kind == id_of(&crate::components::REPAIR_COST_COMPONENT)
            && let Ok(cost) = body.var_int()
        {
            e.repair_cost = cost.max(0);
        } else if kind == id_of(&crate::components::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT)
            && let Ok(amp) = body.var_int()
        {
            e.ominous_amplifier = Some(amp.clamp(0, 4));
        } else if kind == id_of(&crate::components::BLOCK_STATE_COMPONENT)
            && let Ok(pairs) = read_block_state_component(&mut body)
        {
            e.block_state = pairs;
        } else if kind == id_of(&crate::components::BEES_COMPONENT)
            && let Ok(bees) = read_bees_component(&mut body)
        {
            e.bees = bees;
        } else if kind == id_of(&crate::components::MAP_ID_COMPONENT)
            && let Ok(id) = body.var_int()
        {
            e.map_id = Some(id);
        } else if kind == id_of(&crate::components::MAP_POST_PROCESSING_COMPONENT)
            && let Ok(p) = body.var_int()
        {
            e.map_post_processing = Some(p.clamp(0, 1) as u8);
        } else if kind == id_of(&crate::components::TRIM_COMPONENT)
            && let (Ok(material), Ok(pattern)) = (body.var_int(), body.var_int())
        {
            if material > 0 && pattern > 0 {
                e.trim = Some((material - 1, pattern - 1));
            }
        } else if kind == id_of(&crate::components::BANNER_PATTERNS_COMPONENT)
            && let Ok(n) = body.var_int()
        {
            for _ in 0..n.clamp(0, 256) {
                let (Ok(pattern), Ok(color)) = (body.var_int(), body.var_int()) else {
                    break;
                };
                if pattern > 0 && (0..16).contains(&color) {
                    e.banner_patterns.push((pattern - 1, color));
                }
            }
        } else if kind == id_of(&crate::components::BASE_COLOR_COMPONENT)
            && let Ok(color) = body.var_int()
        {
            if (0..16).contains(&color) {
                e.base_color = Some(color);
            }
        } else if kind == id_of(&crate::components::NOTE_BLOCK_SOUND_COMPONENT)
            && let Ok(sound) = body.string(32767)
        {
            e.note_block_sound = Some(sound.to_owned());
        } else if kind == id_of(&crate::components::RARITY_COMPONENT)
            && let Ok(rarity) = body.var_int()
        {
            e.rarity = Some(rarity.clamp(0, 3) as u8);
        } else if kind == id_of(&crate::components::WRITTEN_BOOK_CONTENT_COMPONENT)
            || kind == id_of(&crate::components::WRITABLE_BOOK_CONTENT_COMPONENT)
        {
            e.book_pages = book_page_count(kind, payload);
            known = false;
        } else if kind == id_of(&LORE_COMPONENT)
            && let Ok(n) = body.var_int()
        {
            for _ in 0..n.clamp(0, 256) {
                let Ok(line) = crate::text::read_component(&mut body) else {
                    break;
                };
                e.lore.push(line.to_string());
            }
        } else if id_of(&CHARGED_PROJECTILES_COMPONENT) >= 0
            && kind == id_of(&CHARGED_PROJECTILES_COMPONENT)
            && let Ok(n) = body.var_int()
        {
            for _ in 0..n.clamp(0, 16) {
                if let Ok(Some(st)) = read_stack_template(&mut body, 1) {
                    e.charged.push(st);
                }
            }
        } else if kind == id_of(&crate::components::FIREWORKS_COMPONENT)
            && let Ok(flight) = body.var_int()
            && let Ok(n) = body.var_int()
        {
            let mut explosions = Vec::new();
            for _ in 0..n.clamp(0, 256) {
                let Ok(ex) = read_explosion(&mut body) else {
                    break;
                };
                explosions.push(ex);
            }
            e.fireworks = Some(crate::components::Fireworks { flight, explosions });
        } else if kind == id_of(&crate::components::FIREWORK_EXPLOSION_COMPONENT) {
            if let Ok(ex) = read_explosion(&mut body) {
                e.explosion = Some(ex);
            }
        } else if kind == id_of(&crate::components::SIGN_TEXT_FRONT_COMPONENT) {
            if let Ok(text) = read_sign_text(&mut body) {
                e.sign_front = Some(text);
            }
        } else if kind == id_of(&crate::components::SIGN_TEXT_BACK_COMPONENT) {
            if let Ok(text) = read_sign_text(&mut body) {
                e.sign_back = Some(text);
            }
        } else if kind == id_of(&crate::components::BUNDLE_CONTENTS_COMPONENT) {
            if let Ok(items) = read_bundle_contents(&mut body, 1) {
                e.bundle = items;
                e.bundle_selected = -1;
            }
        } else if kind == id_of(&crate::components::RECIPES_COMPONENT) {
            if let Ok(recipes) = read_recipe_list(&mut body) {
                e.recipes = recipes;
            }
        } else if kind == id_of(&crate::components::PROFILE_COMPONENT) {
            if let Ok(profile) = read_profile(&mut body) {
                e.profile = Some(profile);
            }
        } else if kind == id_of(&crate::components::POT_DECORATIONS_COMPONENT) {
            if let Ok(sides) = read_pot_decorations(&mut body) {
                e.pot_decorations = sides;
            }
        } else if kind == id_of(&crate::components::CAN_PLACE_ON_COMPONENT) {
            if let Ok(pred) = read_adventure(&mut body) {
                e.can_place_on = Some(pred);
            }
        } else if kind == id_of(&crate::components::CAN_BREAK_COMPONENT) {
            if let Ok(pred) = read_adventure(&mut body) {
                e.can_break = Some(pred);
            }
        } else if kind == id_of(&crate::components::USE_REMAINDER_COMPONENT) {
            if let Ok(rest) = read_stack_template(&mut body, 1) {
                e.use_remainder = rest;
            }
        } else if kind == id_of(&crate::components::FOOD_COMPONENT) {
            if let Ok(food) = read_food(&mut body) {
                e.food = Some(food);
            }
        } else if kind == id_of(&crate::components::CONSUMABLE_COMPONENT) {
            if let Ok(item) = read_consumable(&mut body) {
                e.consumable = Some(item);
            }
        } else if kind == id_of(&crate::components::USE_COOLDOWN_COMPONENT) {
            if let Ok(cool) = read_use_cooldown(&mut body) {
                e.use_cooldown = Some(cool);
            }
        } else if kind == id_of(&crate::components::DEATH_PROTECTION_COMPONENT) {
            if let Ok(effects) = read_death_protection(&mut body) {
                e.death_protection = Some(effects);
            }
        } else if kind == id_of(&crate::components::TOOL_COMPONENT) {
            if let Ok(tool) = read_tool(&mut body) {
                e.tool = Some(tool);
            }
        } else if kind == id_of(&crate::components::EQUIPABLE_COMPONENT) {
            if let Ok(eq) = read_equippable(&mut body) {
                e.equippable = Some(eq);
            }
        } else if kind == id_of(&crate::components::SULFUR_CUBE_CONTENT_COMPONENT) {
            if let Ok(Some(body_stack)) = read_stack_template(&mut body, 0) {
                e.sulfur_content = Some(body_stack);
            }
        } else if kind == id_of(&crate::components::BUCKET_ENTITY_DATA_COMPONENT) {
            if let Ok(bytes) = read_network_compound(&mut body) {
                e.bucket_entity = Some(bytes);
            }
        } else if kind == id_of(&crate::components::CUSTOM_MODEL_DATA_COMPONENT) {
            if let Ok(cmd) = read_custom_model_data(&mut body) {
                e.custom_model_data = cmd;
            }
        } else if kind == id_of(&crate::components::UNBREAKABLE_COMPONENT) {
            e.unbreakable = true;
        } else if kind == id_of(&crate::components::POTION_CONTENTS_COMPONENT)
            || !matches!(read_component_value(kind, &mut body, &mut e, 0), Ok(true))
        {
            known = false;
        }
    }
    for _ in 0..removed {
        let kind = r.var_int()?;
        patch.var_int(kind);
        if let Some(name) = crate::components::component_type_name(kind) {
            e.removed.push(name.to_owned());
        }
    }
    if !known {
        let mut raw = Writer::new();
        raw.var_int(raw_added).var_int(removed);
        raw.buf.extend_from_slice(&patch.buf);
        e.raw = Some(raw.buf);
    }
    s.extra = intern(e);
    Ok(Some(s))
}

pub fn set_held_slot(id: i32, slot: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(slot);
    w.buf
}

/// `ClientboundSetExperiencePacket`: полоска, уровень, всего очков.
pub fn set_experience(id: i32, progress: f32, level: i32, total: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f32(progress).var_int(level).var_int(total);
    w.buf
}

pub fn set_health(id: i32, health: f32, food: i32, saturation: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).f32(health).var_int(food).f32(saturation);
    w.buf
}

/// `ClientboundRespawnPacket`: то же описание мира, что при входе, и что сохранить.
pub fn respawn(id: i32, spawn: &SpawnInfo, keep: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id);
    write_spawn_info(&mut w, spawn);
    w.u8(keep);
    w.buf
}

/// `ServerboundClientCommandPacket.Action::PERFORM_RESPAWN`.
pub const PERFORM_RESPAWN: i32 = 0;
/// `ServerboundClientCommandPacket.Action::REQUEST_STATS`.
pub const REQUEST_STATS: i32 = 1;
/// `ServerboundClientCommandPacket.Action::REQUEST_GAMERULE_VALUES`.
pub const REQUEST_GAMERULE_VALUES: i32 = 2;

/// `ClientboundDamageEventPacket` без источника-сущности и позиции.
/// `damage_type` — сетевой ID в реестре `damage_type`.
///
/// `cause` — виновник, `direct` — сущность, задевшая цель сама (снаряд, динамит).
pub fn damage_event(
    id: i32,
    entity_id: i32,
    damage_type: i32,
    cause: Option<i32>,
    direct: Option<i32>,
) -> Vec<u8> {
    let mut w = Writer::new();
    // `ByteBufCodecs.holderRegistry`: номер записи без сдвига.
    // У сущностей-источников 0 — нет, иначе ID + 1.
    w.var_int(id)
        .var_int(entity_id)
        .var_int(damage_type)
        .var_int(cause.map_or(0, |e| e + 1))
        .var_int(direct.map_or(0, |e| e + 1))
        // Точку источника игра пишет, только если её задали явно.
        .bool(false);
    w.buf
}

/// `ClientboundEntityEventPacket`: 3 — смерть живой сущности.
pub fn entity_event(id: i32, entity_id: i32, event: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).i32(entity_id).u8(event);
    w.buf
}

/// `set_entity_data`: общие флаги сущности (индекс 0, сериализатор `BYTE` = 0).
/// Бит 1 — присед, бит 3 — бег, бит 7 — полёт на элитрах.
pub fn set_entity_flags(id: i32, entity_id: i32, flags: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(0)
        .var_int(0)
        .u8(flags)
        .u8(0xff);
    w.buf
}

/// `Entity.DATA_POSE` (индекс 6, сериализатор `POSE` = 20).
pub fn set_entity_pose(id: i32, entity_id: i32, pose: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(6)
        .var_int(20)
        .var_int(i32::from(pose))
        .u8(0xff);
    w.buf
}

/// Модель игрока (`Avatar`): основная рука (15, `HUMANOID_ARM` = 42) и
/// видимые части скина (16, `BYTE` = 0).
/// Пишутся только поля `Some`: как грязные значения `SynchedEntityData`.
pub fn set_player_model(
    id: i32,
    entity_id: i32,
    main_hand: Option<u8>,
    skin_parts: Option<u8>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    if let Some(hand) = main_hand {
        w.u8(15).var_int(42).var_int(i32::from(hand));
    }
    if let Some(skin) = skin_parts {
        w.u8(16).var_int(0).u8(skin);
    }
    w.u8(0xff);
    w.buf
}

/// Общие метаданные сущности: запас воздуха (1) и тики замерзания (7).
pub fn set_entity_air(id: i32, entity_id: i32, air: i32) -> Vec<u8> {
    set_entity_int(id, entity_id, 1, air)
}

pub fn set_entity_frozen(id: i32, entity_id: i32, ticks: i32) -> Vec<u8> {
    set_entity_int(id, entity_id, 7, ticks)
}

/// `Player.DATA_PLAYER_ABSORPTION_ID` (индекс 17, `FLOAT` = 3): жёлтые
/// сердца игрока. Поля 15 и 16 — `Avatar`: ведущая рука и слои скина.
/// Число на месте руки роняет клиент каждого, кто видит игрока.
pub fn set_entity_absorption(id: i32, entity_id: i32, amount: f32) -> Vec<u8> {
    set_entity_float(id, entity_id, 17, amount)
}

/// `Player.DATA_SCORE_ID` (индекс 18): число на экране смерти.
pub fn set_entity_score(id: i32, entity_id: i32, score: i32) -> Vec<u8> {
    set_entity_int(id, entity_id, 18, score)
}

fn set_entity_float(id: i32, entity_id: i32, index: u8, value: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(index)
        .var_int(3)
        .f32(value)
        .u8(0xff);
    w.buf
}

fn set_entity_int(id: i32, entity_id: i32, index: u8, value: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(index)
        .var_int(1)
        .var_int(value)
        .u8(0xff);
    w.buf
}

/// Поза игрока и позиция кровати в `set_entity_data` (Entity.DATA_POSE и
/// LivingEntity.SLEEPING_POS_ID). Пустая позиция возвращает позу стоя.
pub fn set_entity_sleeping(id: i32, entity_id: i32, bed: Option<[i32; 3]>) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(6)
        .var_int(20)
        .var_int(if bed.is_some() { 2 } else { 0 })
        .u8(14)
        .var_int(11)
        .bool(bed.is_some());
    if let Some(pos) = bed {
        w.i64(crate::play::pack_block_pos(pos));
    }
    w.u8(0xff);
    w.buf
}

/// `set_entity_data` предмета-сущности: `ItemEntity.DATA_ITEM` (индекс 8,
/// сериализатор `ITEM_STACK` = 7).
pub fn set_entity_item(id: i32, entity_id: i32, stack: Slot) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id).u8(8).var_int(7);
    write_stack(&mut w, stack);
    w.u8(0xff);
    w.buf
}

/// Цвет зелья у стрелы (`Arrow.DATA_EFFECT_COLOR`, индекс 11, int):
/// `-1` — обычная стрела, иначе цвет облачка/наконечника.
pub fn set_arrow_effect_color(id: i32, entity_id: i32, color: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(11)
        .var_int(1)
        .var_int(color)
        .u8(0xff);
    w.buf
}

/// Величина сферы опыта (`ExperienceOrb.DATA_VALUE`, индекс 8, int).
pub fn set_orb_value(id: i32, entity_id: i32, value: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(8)
        .var_int(1)
        .var_int(value)
        .u8(0xff);
    w.buf
}

/// `FireworkRocketEntity.DATA_ATTACHED_TO_TARGET` (индекс 9, сериализатор
/// `OPTIONAL_UNSIGNED_INT` = 19: `id + 1`, 0 — пусто). Клиент сам ведёт
/// ракету за сущностью и сам разгоняет своего игрока на элитрах.
pub fn set_firework_attached(id: i32, entity_id: i32, attached: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(9)
        .var_int(19)
        .var_int(attached + 1)
        .u8(0xff);
    w.buf
}

/// `PrimedTnt.DATA_FUSE_ID`: оставшиеся тики фитиля (индекс 8, int).
pub fn set_tnt_fuse(id: i32, entity_id: i32, fuse: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(8)
        .var_int(1)
        .var_int(fuse)
        .u8(0xff);
    w.buf
}

/// Данные лодки (`VehicleEntity`/`AbstractBoat`): время удара (8, int),
/// его сторона (9, int), накопленный урон (10, float) и вёсла (11, 12, boolean).
pub fn boat_data(
    id: i32,
    entity_id: i32,
    hurt: i32,
    hurt_dir: i32,
    damage: f32,
    paddles: (bool, bool),
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    w.u8(8).var_int(1).var_int(hurt);
    w.u8(9).var_int(1).var_int(hurt_dir);
    w.u8(10).var_int(3).f32(damage);
    w.u8(11).var_int(8).bool(paddles.0);
    w.u8(12).var_int(8).bool(paddles.1);
    w.u8(0xff);
    w.buf
}

/// Удар по транспорту (`VehicleEntity`): время удара (8), сторона (9), урон (10).
pub fn boat_data_hurt(id: i32, entity_id: i32, hurt: i32, hurt_dir: i32, damage: f32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    w.u8(8).var_int(1).var_int(hurt);
    w.u8(9).var_int(1).var_int(hurt_dir);
    w.u8(10).var_int(3).f32(damage);
    w.u8(0xff);
    w.buf
}

/// Данные рамки (`HangingEntity`/`ItemFrame`): невидимость (флаги 0, бит 0x20),
/// сторона (8, `DIRECTION` = 12, 3D-номер), предмет (9, `ITEM_STACK`) и
/// поворот предмета (10, int). Пишутся только переданные поля — как
/// `packDirty`/`getNonDefaultValues` у ванили.
pub fn item_frame_data(
    id: i32,
    entity_id: i32,
    facing: Option<i32>,
    item: Option<Slot>,
    rotation: Option<i32>,
    invisible: Option<bool>,
) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id).var_int(entity_id);
    if let Some(v) = invisible {
        w.u8(0).var_int(0).u8(if v { 0x20 } else { 0 });
    }
    if let Some(v) = facing {
        w.u8(8).var_int(12).var_int(v);
    }
    if let Some(v) = item {
        w.u8(9).var_int(7);
        write_stack(&mut w, v);
    }
    if let Some(v) = rotation {
        w.u8(10).var_int(1).var_int(v);
    }
    w.u8(0xff);
    w.buf
}

/// `MinecartFurnace.DATA_ID_FUEL` (индекс 13, boolean): печь горит.
pub fn furnace_cart_fuel(id: i32, entity_id: i32, lit: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(entity_id)
        .u8(13)
        .var_int(8)
        .bool(lit)
        .u8(0xff);
    w.buf
}

/// `take_item_entity`: анимация подбора (предмет летит к игроку).
pub fn take_item_entity(id: i32, item_entity: i32, collector: i32, amount: i32) -> Vec<u8> {
    let mut w = Writer::new();
    w.var_int(id)
        .var_int(item_entity)
        .var_int(collector)
        .var_int(amount);
    w.buf
}

pub const ENTITY_EVENT_DEATH: u8 = 3;
/// Уменьшенный экран F3 (`reduced_debug_info` включено).
pub const ENTITY_EVENT_REDUCE_DEBUG: u8 = 22;
/// Полный экран F3 (`reduced_debug_info` выключено).
pub const ENTITY_EVENT_FULL_DEBUG: u8 = 23;
/// Сломался предмет в основной руке (`EquipmentSlot.MAINHAND`).
pub const ENTITY_EVENT_BREAK_MAINHAND: u8 = 47;
/// Сломался предмет во второй руке.
pub const ENTITY_EVENT_BREAK_OFFHAND: u8 = 48;
/// Уровень прав игрока для клиента: 24 + уровень (0..=4).
pub const ENTITY_EVENT_PERMISSION_LEVEL_0: u8 = 24;
/// Использование предмета закончено (еда съедена).
pub const ENTITY_EVENT_USE_ITEM_COMPLETE: u8 = 9;

#[cfg(test)]
mod tests {
    use super::*;

    /// `DamageType.STREAM_CODEC` — `holderRegistry`: номер без сдвига, а у
    /// виновников 0 значит «нет».
    #[test]
    fn damage_event_sends_plain_type_id() {
        assert_eq!(damage_event(1, 2, 5, None, None), [1, 2, 5, 0, 0, 0]);
        assert_eq!(damage_event(1, 2, 5, Some(7), Some(8)), [1, 2, 5, 8, 9, 0]);
    }

    #[test]
    fn mount_screen_open_has_columns_and_entity() {
        let packet = mount_screen_open(90, 7, 5, 1234);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 90);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.var_int().unwrap(), 5);
        assert_eq!(r.i32().unwrap(), 1234);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn sleeping_metadata_has_pose_and_optional_bed_position() {
        let bed = [12, 64, -3];
        let packet = set_entity_sleeping(42, 7, Some(bed));
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 42);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.u8().unwrap(), 6);
        assert_eq!(r.var_int().unwrap(), 20);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.u8().unwrap(), 14);
        assert_eq!(r.var_int().unwrap(), 11);
        assert!(r.bool().unwrap());
        assert_eq!(r.i64().unwrap(), crate::play::pack_block_pos(bed));
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());

        let packet = set_entity_sleeping(42, 7, None);
        let mut r = Reader::new(&packet);
        assert_eq!(r.var_int().unwrap(), 42);
        assert_eq!(r.var_int().unwrap(), 7);
        assert_eq!(r.u8().unwrap(), 6);
        assert_eq!(r.var_int().unwrap(), 20);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.u8().unwrap(), 14);
        assert_eq!(r.var_int().unwrap(), 11);
        assert!(!r.bool().unwrap());
        assert_eq!(r.u8().unwrap(), 0xff);
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn stored_components_reach_the_client_patch() {
        use std::sync::atomic::Ordering;
        crate::components::POTION_CONTENTS_COMPONENT.store(53, Ordering::Relaxed);
        crate::components::ATTRIBUTE_MODIFIERS_COMPONENT.store(16, Ordering::Relaxed);
        crate::components::CONTAINER_LOOT_COMPONENT.store(82, Ordering::Relaxed);
        crate::components::set_attribute_names([("minecraft:attack_damage".into(), 4)]);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                potion_color: Some(0x112233),
                potion_effects: vec![crate::components::PotionEffect {
                    effect: 2,
                    amplifier: 1,
                    duration: 40,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                }],
                attribute_modifiers: vec![crate::components::AttributeModifier {
                    attribute: "minecraft:attack_damage".into(),
                    id: "minecraft:bonus".into(),
                    amount_bits: 2.5f64.to_bits(),
                    operation: "add_value".into(),
                    slot: Some("mainhand".into()),
                    display: Default::default(),
                }],
                container_loot: Some(
                    "{loot_table:\"minecraft:chests/spawn_bonus_chest\",seed:7L}".into(),
                ),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 3);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 53);
        assert!(!r.bool().unwrap());
        assert!(r.bool().unwrap());
        assert_eq!(r.i32().unwrap(), 0x112233);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 40);
        assert!(!r.bool().unwrap());
        assert!(r.bool().unwrap());
        assert!(r.bool().unwrap());
        assert!(!r.bool().unwrap());
        assert!(!r.bool().unwrap());
        assert_eq!(r.var_int().unwrap(), 16);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 4);
        assert_eq!(r.string(64).unwrap(), "minecraft:bonus");
        assert_eq!(r.f64().unwrap(), 2.5);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 82);
        // У `container_loot` нет своего кодека: ваниль читает его сетевым NBT.
        assert_eq!(
            read_loot_tag(&mut r).unwrap(),
            "{loot_table:\"minecraft:chests/spawn_bonus_chest\",seed:7L}"
        );
        assert!(r.remaining().is_empty());
    }

    #[test]
    fn stack_roundtrip() {
        let mut w = Writer::new();
        write_stack(
            &mut w,
            Some(Stack {
                item: 300,
                count: 64,
                damage: 0,
                extra: 0,
            }),
        );
        write_stack(&mut w, None);
        let mut r = Reader::new(&w.buf);
        assert_eq!(read_stack(&mut r).unwrap(), Some(Stack::new(300, 64)));
        assert_eq!(read_stack(&mut r).unwrap(), None);
        assert!(r.remaining().is_empty());
    }

    /// Вложенность глубже предела — ошибка разбора, а не рекурсия до переполнения стека.
    #[test]
    fn nested_stack_depth_is_capped() {
        let mut w = Writer::new();
        write_stack(&mut w, Some(Stack::new(300, 1)));
        assert!(read_stack_at(&mut Reader::new(&w.buf), MAX_STACK_DEPTH).is_ok());
        assert!(read_stack_at(&mut Reader::new(&w.buf), MAX_STACK_DEPTH + 1).is_err());
    }

    #[test]
    fn unknown_component_patch_roundtrips() {
        let mut w = Writer::new();
        w.var_int(1)
            .var_int(10)
            .var_int(1)
            .var_int(0)
            .var_int(42)
            .var_int(7);
        let original = w.buf.clone();
        let stack = read_stack(&mut Reader::new(&original)).unwrap();
        let mut out = Writer::new();
        write_stack(&mut out, stack);
        assert_eq!(out.buf, original);
    }

    /// `minecraft:block_entity_data`: тип реестра + сетевой NBT, в креативе
    /// перед компонентом стоит длина.
    #[test]
    fn block_entity_data_roundtrips_over_network() {
        use std::sync::atomic::Ordering;
        crate::components::BLOCK_ENTITY_DATA_COMPONENT.store(302, Ordering::Relaxed);
        let data = vec![10, 0];
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                block_entity_data: Some(crate::components::BlockEntityData {
                    kind: 0,
                    tag: data.clone(),
                }),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 302);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.remaining(), &data);

        let mut c = Writer::new();
        c.u16(0)
            .var_int(1)
            .var_int(10)
            .var_int(1)
            .var_int(0)
            .var_int(302)
            .var_int(3)
            .var_int(0);
        c.buf.extend_from_slice(&data);
        let (_, back) = read_creative_slot(&mut Reader::new(&c.buf)).unwrap();
        assert_eq!(
            crate::components::get(back.unwrap().extra).block_entity_data,
            Some(crate::components::BlockEntityData { kind: 0, tag: data })
        );
    }

    #[test]
    fn sulfur_bucket_components_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::SULFUR_CUBE_CONTENT_COMPONENT.store(80, Ordering::Relaxed);
        crate::components::BUCKET_ENTITY_DATA_COMPONENT.store(81, Ordering::Relaxed);
        let nbt = vec![10, 3, 0, 3, b'a', b'g', b'e', 0, 0, 0, 5, 0];
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                sulfur_content: Some(Stack::new(7, 1)),
                bucket_entity: Some(nbt.clone()),
                ..Default::default()
            }),
            ..Stack::new(9, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let back = read_stack(&mut Reader::new(&w.buf)).unwrap().unwrap();
        let extra = crate::components::get(back.extra);
        assert_eq!(extra.sulfur_content.unwrap().item, 7);
        assert_eq!(extra.bucket_entity.as_deref(), Some(nbt.as_slice()));
    }

    /// `minecraft:entity_data`: тот же формат, что у `block_entity_data`.
    #[test]
    fn entity_data_roundtrips_over_network() {
        use std::sync::atomic::Ordering;
        crate::components::ENTITY_DATA_COMPONENT.store(303, Ordering::Relaxed);
        let data = vec![10, 0];
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                entity_data: Some(crate::components::BlockEntityData {
                    kind: 0,
                    tag: data.clone(),
                }),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 303);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.remaining(), &data);

        let mut c = Writer::new();
        c.u16(0)
            .var_int(1)
            .var_int(10)
            .var_int(1)
            .var_int(0)
            .var_int(303)
            .var_int(3)
            .var_int(0);
        c.buf.extend_from_slice(&data);
        let (_, back) = read_creative_slot(&mut Reader::new(&c.buf)).unwrap();
        assert_eq!(
            crate::components::get(back.unwrap().extra).entity_data,
            Some(crate::components::BlockEntityData { kind: 0, tag: data })
        );
    }

    #[test]
    fn legacy_custom_model_data_and_unbreakable_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::CUSTOM_MODEL_DATA_COMPONENT.store(300, Ordering::Relaxed);
        crate::components::UNBREAKABLE_COMPONENT.store(301, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                custom_model_data: Some(crate::components::CustomModelData::from_legacy(42)),
                unbreakable: true,
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));

        let rich = Stack {
            extra: crate::components::intern(crate::components::Extra {
                custom_model_data: Some(crate::components::CustomModelData {
                    floats: vec![1.5f32.to_bits(), 2.0f32.to_bits()],
                    flags: vec![true, false],
                    strings: vec!["trim".into()],
                    colors: vec![0xff0000],
                }),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(rich));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(rich));
    }

    #[test]
    fn firework_explosion_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::FIREWORK_EXPLOSION_COMPONENT.store(310, Ordering::Relaxed);
        crate::components::FIREWORKS_COMPONENT.store(311, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                explosion: Some(crate::components::Explosion {
                    shape: 2,
                    colors: vec![11_743_532],
                    fade: vec![1_973_019],
                    trail: true,
                    twinkle: false,
                }),
                fireworks: Some(crate::components::Fireworks {
                    flight: 2,
                    explosions: vec![crate::components::Explosion {
                        shape: 2,
                        colors: vec![11_743_532],
                        fade: vec![1_973_019],
                        trail: true,
                        twinkle: false,
                    }],
                }),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let back = read_stack(&mut Reader::new(&w.buf)).unwrap().unwrap();
        let got = crate::components::get(back.extra);
        let want = crate::components::get(stack.extra);
        assert_eq!(got.explosion, want.explosion, "explosion");
        assert_eq!(got.fireworks, want.fireworks, "fireworks");
        assert_eq!(back, stack);
    }

    #[test]
    fn sign_text_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::SIGN_TEXT_FRONT_COMPONENT.store(118, Ordering::Relaxed);
        crate::components::SIGN_TEXT_BACK_COMPONENT.store(119, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                sign_front: Some(crate::components::SignText {
                    messages: vec![
                        r#""Hello""#.into(),
                        r#""""#.into(),
                        r#""""#.into(),
                        r#""""#.into(),
                    ],
                    filtered: None,
                    color: "red".into(),
                    glowing: true,
                }),
                sign_back: Some(crate::components::SignText {
                    messages: vec![
                        r#""A""#.into(),
                        r#""B""#.into(),
                        r#""C""#.into(),
                        r#""D""#.into(),
                    ],
                    filtered: Some(vec![
                        r#""a""#.into(),
                        r#""b""#.into(),
                        r#""c""#.into(),
                        r#""d""#.into(),
                    ]),
                    color: "black".into(),
                    glowing: false,
                }),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let back = read_stack(&mut Reader::new(&w.buf)).unwrap().unwrap();
        let got = crate::components::get(back.extra);
        let want = crate::components::get(stack.extra);
        assert_eq!(got.sign_front, want.sign_front);
        assert_eq!(got.sign_back, want.sign_back);
        assert_eq!(back, stack);
    }

    #[test]
    fn bundle_contents_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::BUNDLE_CONTENTS_COMPONENT.store(52, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                bundle: vec![Stack::new(3, 4), Stack::new(11, 1)],
                bundle_selected: 1,
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let back = read_stack(&mut Reader::new(&w.buf)).unwrap().unwrap();
        let got = crate::components::get(back.extra);
        assert_eq!(got.bundle.len(), 2);
        assert_eq!(got.bundle[0].item, 3);
        assert_eq!(got.bundle[0].count, 4);
        assert_eq!(got.bundle[1].item, 11);
        // Кодек — только список: выбранный индекс клиенту не уходит.
        assert_eq!(got.bundle_selected, -1);
    }

    #[test]
    fn knowledge_book_recipes_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::RECIPES_COMPONENT.store(68, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                recipes: vec!["minecraft:oak_planks".into(), "minecraft:stick".into()],
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let back = read_stack(&mut Reader::new(&w.buf)).unwrap().unwrap();
        let got = crate::components::get(back.extra);
        assert_eq!(
            got.recipes,
            vec![
                "minecraft:oak_planks".to_owned(),
                "minecraft:stick".to_owned()
            ]
        );
        assert_eq!(back, stack);
    }

    #[test]
    fn head_profile_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::PROFILE_COMPONENT.store(72, Ordering::Relaxed);
        let profile = crate::components::ItemProfile {
            name: Some("Ada".into()),
            id: Some(uuid::Uuid::nil()),
            properties: vec![crate::components::ProfileProperty {
                name: "textures".into(),
                value: "abc".into(),
                signature: None,
            }],
            texture: None,
            cape: None,
            elytra: None,
            slim: Some(true),
        };
        let mut body = Writer::new();
        super::write_profile(&mut body, &profile);
        assert_eq!(body.buf[0], 1);
        assert_eq!(&body.buf[1..17], &[0; 16]);
        assert_eq!(&body.buf[17..21], &[3, b'A', b'd', b'a']);
        assert_eq!(
            super::read_profile(&mut Reader::new(&body.buf)).unwrap(),
            profile
        );
        let named = crate::components::ItemProfile {
            name: Some("Ada".into()),
            id: None,
            properties: Vec::new(),
            texture: None,
            cape: None,
            elytra: None,
            slim: None,
        };
        let mut partial = Writer::new();
        super::write_profile(&mut partial, &named);
        assert_eq!(partial.buf, [0, 1, 3, b'A', b'd', b'a', 0, 0, 0, 0, 0, 0]);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                profile: Some(profile),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn equippable_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::EQUIPABLE_COMPONENT.store(51, Ordering::Relaxed);
        crate::components::set_sounds(vec![
            "minecraft:item.armor.equip_diamond".into(),
            "minecraft:item.shears.snip".into(),
        ]);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                equippable: Some(crate::components::Equippable {
                    slot: 4,
                    equip_sound: Some("minecraft:item.armor.equip_diamond".into()),
                    asset: Some("minecraft:diamond".into()),
                    camera_overlay: None,
                    allowed: Some(crate::components::BlockSet::Tag(
                        "minecraft:can_wear_horse_armor".into(),
                    )),
                    dispensable: true,
                    swappable: false,
                    damage_on_hurt: false,
                    equip_on_interact: true,
                    can_be_sheared: true,
                    shearing_sound: None,
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn tool_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::TOOL_COMPONENT.store(50, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                tool: Some(crate::components::ItemTool {
                    default_speed_bits: 2.0f32.to_bits(),
                    damage_per_block: 2,
                    creative: false,
                    rules: vec![crate::components::ItemToolRule {
                        blocks: crate::components::BlockSet::Tag(
                            "minecraft:mineable/pickaxe".into(),
                        ),
                        speed_bits: Some(8.0f32.to_bits()),
                        correct: Some(true),
                    }],
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn death_protection_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::DEATH_PROTECTION_COMPONENT.store(49, Ordering::Relaxed);
        crate::components::set_effects(vec!["minecraft:regeneration".into()]);
        let effects = vec![
            crate::components::ConsumeFx {
                kind: crate::components::ConsumeFx::CLEAR,
                probability_bits: 1.0f32.to_bits(),
                apply: Vec::new(),
                remove: Vec::new(),
                sound: None,
                diameter_bits: 16.0f32.to_bits(),
                directional: true,
            },
            crate::components::ConsumeFx {
                kind: crate::components::ConsumeFx::APPLY,
                probability_bits: 1.0f32.to_bits(),
                apply: vec![crate::components::PotionEffect {
                    effect: 0,
                    amplifier: 1,
                    duration: 900,
                    ambient: false,
                    show_particles: true,
                    show_icon: true,
                }],
                remove: Vec::new(),
                sound: None,
                diameter_bits: 16.0f32.to_bits(),
                directional: true,
            },
        ];
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                death_protection: Some(effects),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
        let empty = Stack {
            extra: crate::components::intern(crate::components::Extra {
                death_protection: Some(Vec::new()),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut bare = Writer::new();
        write_stack(&mut bare, Some(empty));
        assert_eq!(
            read_stack(&mut Reader::new(&bare.buf)).unwrap(),
            Some(empty)
        );
    }

    #[test]
    fn use_cooldown_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::USE_COOLDOWN_COMPONENT.store(48, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                use_cooldown: Some(crate::components::UseCooldown {
                    seconds_bits: 1.0f32.to_bits(),
                    group: Some("minecraft:chorus_fruit".into()),
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn consumable_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::CONSUMABLE_COMPONENT.store(47, Ordering::Relaxed);
        crate::components::set_effects(vec!["minecraft:speed".into()]);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                consumable: Some(crate::components::Consumable {
                    seconds_bits: 0.5f32.to_bits(),
                    animation: 2,
                    sound: Some("minecraft:entity.generic.drink".into()),
                    particles: false,
                    effects: vec![crate::components::ConsumeFx {
                        kind: crate::components::ConsumeFx::APPLY,
                        probability_bits: 1.0f32.to_bits(),
                        apply: vec![crate::components::PotionEffect {
                            effect: 0,
                            amplifier: 1,
                            duration: 200,
                            ambient: false,
                            show_particles: true,
                            show_icon: true,
                        }],
                        remove: Vec::new(),
                        sound: None,
                        diameter_bits: 16.0f32.to_bits(),
                        directional: true,
                    }],
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn food_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::FOOD_COMPONENT.store(46, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                food: Some(crate::components::FoodStats {
                    nutrition: 6,
                    saturation_bits: 1.2f32.to_bits(),
                    can_always_eat: true,
                }),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn use_remainder_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::USE_REMAINDER_COMPONENT.store(45, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                use_remainder: Some(Stack::new(10, 1)),
                ..Default::default()
            }),
            ..Stack::new(1, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn can_break_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::CAN_BREAK_COMPONENT.store(15, Ordering::Relaxed);
        crate::components::set_block_protocol_ids(std::collections::HashMap::from([(
            "minecraft:stone".into(),
            1,
        )]));
        let pred = crate::components::AdventurePredicate {
            predicates: vec![crate::components::BlockExpect {
                blocks: Some(crate::components::BlockSet::Blocks(vec![(
                    "minecraft:stone".into(),
                    -1,
                )])),
                state: vec![(
                    "axis".into(),
                    crate::components::StateExpect::Exact("y".into()),
                )],
            }],
        };
        let mut body = Writer::new();
        write_adventure(&mut body, &pred);
        assert_eq!(
            body.buf,
            vec![
                1, 1, 2, 1, 1, 1, 4, b'a', b'x', b'i', b's', 1, 1, b'y', 0, 0, 0,
            ]
        );
        let back = read_adventure(&mut Reader::new(&body.buf)).unwrap();
        assert_eq!(
            back.predicates[0].blocks,
            Some(crate::components::BlockSet::Blocks(vec![(
                String::new(),
                1
            )]))
        );
        assert!(crate::components::adventure_matches(
            &back,
            "minecraft:stone",
            Some(1),
            |key| (key == "axis").then_some("y"),
            |_| false,
        ));
    }

    #[test]
    fn pot_decorations_roundtrip() {
        use std::sync::atomic::Ordering;
        crate::components::POT_DECORATIONS_COMPONENT.store(76, Ordering::Relaxed);
        let sides = [Some(4), None, Some(5), None];
        let mut body = Writer::new();
        super::write_pot_decorations(&mut body, &sides);
        assert_eq!(body.buf, [1, 4, 1, 0, 0, 0, 1, 5, 1, 0, 0, 0]);
        assert_eq!(
            super::read_pot_decorations(&mut Reader::new(&body.buf)).unwrap(),
            Some(sides)
        );
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                pot_decorations: Some(sides),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn container_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::CONTAINER_COMPONENT.store(200, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                container: vec![Some(Stack::new(10, 3)), None, Some(Stack::new(11, 1))],
                ..Default::default()
            }),
            ..Stack::new(20, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn repair_cost_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::REPAIR_COST_COMPONENT.store(123, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                repair_cost: 7,
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn block_state_roundtrips_sorted_pairs() {
        use std::sync::atomic::Ordering;
        crate::components::BLOCK_STATE_COMPONENT.store(78, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                block_state: Some(vec![
                    ("honey_level".into(), "5".into()),
                    ("facing".into(), "north".into()),
                ]),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn tooltip_display_roundtrips_hidden_components() {
        use std::sync::atomic::Ordering;
        crate::components::TOOLTIP_DISPLAY_COMPONENT.store(18, Ordering::Relaxed);
        let hidden = Stack {
            extra: crate::components::intern(crate::components::Extra {
                hide_tooltip: false,
                hidden_components: vec![4, 9],
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(hidden));
        // `split_lines` (по умолчанию да), `hide_tooltip`, две скрытых.
        assert!(w.buf.ends_with(&[18, 1, 0, 2, 4, 9]), "{:?}", w.buf);
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(hidden));
    }

    #[test]
    fn bees_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::BEES_COMPONENT.store(79, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                bees: vec![crate::components::HiveBee {
                    kind: 11,
                    entity: vec![10, 0],
                    ticks_in_hive: 4,
                    min_ticks_in_hive: 0,
                }],
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn ominous_amplifier_roundtrips_including_zero() {
        use std::sync::atomic::Ordering;
        crate::components::OMINOUS_BOTTLE_AMPLIFIER_COMPONENT.store(140, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                ominous_amplifier: Some(0),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn trim_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::TRIM_COMPONENT.store(124, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                trim: Some((2, 5)),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn banner_patterns_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::BANNER_PATTERNS_COMPONENT.store(125, Ordering::Relaxed);
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                banner_patterns: vec![(2, 14), (5, 0)],
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
    }

    #[test]
    fn book_edit_keeps_unknown_component_tail() {
        use std::sync::atomic::Ordering;
        crate::components::WRITTEN_BOOK_CONTENT_COMPONENT.store(127, Ordering::Relaxed);
        let book = crate::components::Book {
            written: true,
            pages: vec![(serde_json::json!("old").to_string(), None)],
            title: (serde_json::json!("T").to_string(), None),
            author: "A".into(),
            generation: 0,
            resolved: true,
        };
        // Патч: книга, затем неизвестный компонент 200 с полезной нагрузкой 42.
        let mut patch = Writer::new();
        patch.var_int(2).var_int(0).var_int(127);
        super::write_book(&mut patch, &book);
        patch.var_int(250).var_int(42);
        let stack = super::read_stack_tail(&mut Reader::new(&patch.buf), 1, 1, 0)
            .unwrap()
            .unwrap();
        let extra = crate::components::get(stack.extra);
        assert!(extra.raw.is_none());
        assert!(extra.raw_tail.is_some(), "хвост не сохранился");
        assert!(extra.book.is_some());
        // Правим страницу: известное поле переписывается, хвост остаётся.
        let mut edited = (*extra).clone();
        if let Some(book) = edited.book.as_mut() {
            book.pages[0].0 = serde_json::json!("new").to_string();
        }
        let edited = Stack {
            extra: crate::components::intern(edited),
            ..stack
        };
        let mut w = Writer::new();
        write_patch(&mut w, &edited);
        assert!(
            w.buf.ends_with(&[0xfa, 0x01, 0x2a]),
            "неизвестный компонент потерян"
        );
        let round = super::read_stack_tail(&mut Reader::new(&w.buf), 1, 1, 0)
            .unwrap()
            .unwrap();
        let extra = crate::components::get(round.extra);
        let page = &extra.book.as_ref().unwrap().pages[0].0;
        assert!(page.contains("new"), "{page}");
        assert!(extra.raw_tail.is_some());
    }

    #[test]
    fn book_page_counts_decode_from_component_payloads() {
        use std::sync::atomic::Ordering;
        crate::components::WRITABLE_BOOK_CONTENT_COMPONENT.store(126, Ordering::Relaxed);
        crate::components::WRITTEN_BOOK_CONTENT_COMPONENT.store(127, Ordering::Relaxed);
        let mut writable = Writer::new();
        writable.var_int(3);
        assert_eq!(super::book_page_count(126, &writable.buf), Some(3));
        let mut written = Writer::new();
        written
            .string("Title")
            .bool(false)
            .string("Author")
            .var_int(0)
            .var_int(5);
        assert_eq!(super::book_page_count(127, &written.buf), Some(5));
    }

    #[test]
    fn written_book_component_roundtrips() {
        use std::sync::atomic::Ordering;
        crate::components::WRITABLE_BOOK_CONTENT_COMPONENT.store(126, Ordering::Relaxed);
        crate::components::WRITTEN_BOOK_CONTENT_COMPONENT.store(127, Ordering::Relaxed);
        for written in [false, true] {
            let page = |t: &str| {
                if written {
                    format!("{{\"text\":\"{t}\"}}")
                } else {
                    t.to_owned()
                }
            };
            let book = crate::components::Book {
                written,
                pages: vec![(page("one"), None), (page("two"), Some(page("t*o")))],
                title: if written {
                    ("T".into(), None)
                } else {
                    Default::default()
                },
                author: if written {
                    "Steve".into()
                } else {
                    String::new()
                },
                generation: i32::from(written),
                resolved: written,
            };
            let stack = Stack {
                extra: crate::components::intern(crate::components::Extra {
                    book_pages: Some(2),
                    book: Some(book),
                    ..Default::default()
                }),
                ..Stack::new(10, 1)
            };
            let mut w = Writer::new();
            write_stack(&mut w, Some(stack));
            assert_eq!(read_stack(&mut Reader::new(&w.buf)).unwrap(), Some(stack));
        }
    }

    #[test]
    fn trim_overlays_unknown_component_without_losing_it() {
        use std::sync::atomic::Ordering;
        crate::components::TRIM_COMPONENT.store(124, Ordering::Relaxed);
        let original = vec![1, 0, 42, 7];
        let stack = Stack {
            extra: crate::components::intern(crate::components::Extra {
                trim: Some((2, 5)),
                raw: Some(original),
                ..Default::default()
            }),
            ..Stack::new(10, 1)
        };
        let mut w = Writer::new();
        write_stack(&mut w, Some(stack));
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.var_int().unwrap(), 1);
        assert_eq!(r.var_int().unwrap(), 10);
        assert_eq!(r.var_int().unwrap(), 2);
        assert_eq!(r.var_int().unwrap(), 0);
        assert_eq!(r.var_int().unwrap(), 124);
        assert_eq!((r.var_int().unwrap(), r.var_int().unwrap()), (3, 6));
        assert_eq!(r.remaining(), &[42, 7]);
    }

    #[test]
    fn creative_trim_keeps_unknown_patch_once() {
        use std::sync::atomic::Ordering;
        crate::components::TRIM_COMPONENT.store(124, Ordering::Relaxed);
        let mut packet = Writer::new();
        packet
            .u16(36)
            .var_int(1)
            .var_int(10)
            .var_int(2)
            .var_int(0)
            .var_int(42)
            .var_int(1)
            .u8(7)
            .var_int(124)
            .var_int(2)
            .var_int(3)
            .var_int(6);
        let (_, stack) = read_creative_slot(&mut Reader::new(&packet.buf)).unwrap();
        assert_eq!(
            crate::components::get(stack.unwrap().extra).trim,
            Some((2, 5))
        );
        let mut out = Writer::new();
        write_stack(&mut out, stack);
        assert_eq!(out.buf, vec![1, 10, 2, 0, 124, 3, 6, 42, 7]);
    }

    #[test]
    fn creative_slot_drops_component_length_prefix() {
        let mut w = Writer::new();
        // Слот 36, зелье ×1, один компонент типа 53 длиной 3 байта.
        w.u16(36)
            .var_int(1)
            .var_int(10)
            .var_int(1)
            .var_int(0)
            .var_int(53)
            .var_int(3);
        w.buf.extend_from_slice(&[1, 2, 0]);
        let (slot, stack) = read_creative_slot(&mut Reader::new(&w.buf)).unwrap();
        assert_eq!(slot, 36);
        let mut out = Writer::new();
        write_stack(&mut out, stack);
        let mut expect = Writer::new();
        expect
            .var_int(1)
            .var_int(10)
            .var_int(1)
            .var_int(0)
            .var_int(53);
        expect.buf.extend_from_slice(&[1, 2, 0]);
        assert_eq!(out.buf, expect.buf);
    }

    #[test]
    fn click_with_hashed_components() {
        let mut w = Writer::new();
        w.var_int(0).var_int(5).u16(36).u8(0).var_int(0).var_int(2);
        // Слот 36: пусто; слот 9: камень ×3 с одним хэшем компонента.
        w.u16(36).bool(false);
        w.u16(9)
            .bool(true)
            .var_int(1)
            .var_int(3)
            .var_int(1)
            .var_int(7)
            .i32(-1)
            .var_int(0);
        // На курсоре: земля ×1.
        w.bool(true).var_int(28).var_int(1).var_int(0).var_int(0);
        let c = read_container_click(&mut Reader::new(&w.buf)).unwrap();
        assert_eq!(c.state, 5);
        assert_eq!(
            c.changed,
            vec![
                (36, None),
                (
                    9,
                    Some(Stack {
                        item: 1,
                        count: 3,
                        damage: 0,
                        extra: 0
                    })
                )
            ]
        );
        assert_eq!(
            c.carried,
            Some(Stack {
                item: 28,
                count: 1,
                damage: 0,
                extra: 0
            })
        );
    }

    #[test]
    fn hashed_stack_component_count_is_bounded() {
        let mut w = Writer::new();
        w.bool(true).var_int(1).var_int(1).var_int(1000);
        assert!(read_hashed_stack(&mut Reader::new(&w.buf)).is_err());
    }

    #[test]
    fn stack_component_count_is_bounded() {
        let mut w = Writer::new();
        w.var_int(1).var_int(1).var_int(1000).var_int(0);
        assert!(read_stack_at(&mut Reader::new(&w.buf), 0).is_err());
    }

    /// `Player.DATA_PLAYER_ABSORPTION_ID`: 15 и 16 заняты `Avatar` (рука и
    /// слои скина), сдвиг выкидывал всех, кто видит игрока.
    #[test]
    fn absorption_uses_index_seventeen() {
        let bytes = set_entity_absorption(64, 7, 16.0);
        assert_eq!(bytes, [0x40, 7, 17, 3, 0x41, 0x80, 0, 0, 0xff]);
    }

    #[test]
    fn arrow_effect_color_uses_index_eleven() {
        let bytes = set_arrow_effect_color(64, 7, -1);
        assert_eq!(
            bytes,
            vec![0x40, 7, 11, 1, 0xff, 0xff, 0xff, 0xff, 0x0f, 0xff]
        );
    }

    #[test]
    fn lp_vec3_matches_vanilla() {
        let enc = |v| {
            let mut w = Writer::new();
            crate::play::lp_vec3(&mut w, v);
            w.buf
        };
        assert_eq!(enc([0.0; 3]), [0]);
        // Масштаб 1, оси (0.5, 0, -0.5): 24575, 16383, 8192 (round((c*0.5+0.5)*32766)).
        let p: i64 = 1 | 24575 << 3 | 16383 << 18 | 8192 << 33;
        let mut want = vec![p as u8, (p >> 8) as u8];
        want.extend(((p >> 16) as u32).to_be_bytes());
        assert_eq!(enc([0.5, 0.0, -0.5]), want);
        // Масштаб 5 не влезает в 2 бита: продолжение varint(1).
        assert_eq!(enc([5.0, 0.0, 0.0])[0] & 7, 4 | 1);
        assert_eq!(*enc([5.0, 0.0, 0.0]).last().unwrap(), 1);
    }
}
