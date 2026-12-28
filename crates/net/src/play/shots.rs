//! Выстрелы: стрелы, трезубцы, ракеты.

use super::*;

#[own_unit]
impl PlayPlan {
    /// `FireworkRocketItem.use` в полёте на элитрах: ракета цепляется к
    /// игроку (`DATA_ATTACHED_TO_TARGET`), и разгон считает его клиент.
    /// Звук запуска — первый тик ракеты (`life == 0`), всем вокруг.
    pub(super) fn boost_rocket(&self, uuid: Uuid, entity_id: i32, stack: Stack) -> Option<i32> {
        let (feet, _, _) = self.player_at(uuid)?;
        let mut rocket = self.new_rocket(stack, feet);
        rocket.vel = [0.0; 3];
        rocket.owner = Some(uuid);
        rocket.attached = Some(uuid);
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        self.sim().arrows.lock().unwrap().insert(id, rocket);
        self.mark_work();
        self.hub.send(
            None,
            play::add_entity_moving(
                self.ids.add_entity,
                id,
                Uuid::from_u128(rand::random()),
                self.survival.firework_entity_type,
                feet,
                [0.0; 3],
                0.0,
                0.0,
                0,
            ),
        );
        self.hub.send(
            None,
            chunkwake_protocol::inventory::set_firework_attached(
                self.ids.set_entity_data,
                id,
                entity_id,
            ),
        );
        self.hub.send(
            None,
            chunkwake_protocol::inventory::set_entity_item(
                self.ids.set_entity_data,
                id,
                Some(stack),
            ),
        );
        self.play_sound(
            None,
            "minecraft:entity.firework_rocket.launch",
            crate::sounds::AMBIENT,
            feet,
            3.0,
            1.0,
        );
        Some(id)
    }

    /// `World.spawnArrow`: обычная, спектральная или зельевая стрела.
    pub(super) fn arrow_shot(
        &self,
        pos: [f64; 3],
        vel: [f64; 3],
        kind: &'static str,
    ) -> crate::arrows::Arrow {
        let mut arrow = crate::arrows::Arrow::flight(pos, vel, false);
        arrow.entity = Some(kind);
        arrow.pickup_item = match kind {
            "minecraft:spectral_arrow" => self.item_id("minecraft:spectral_arrow").map(|item| {
                chunkwake_protocol::inventory::Stack {
                    item,
                    count: 1,
                    damage: 0,
                    extra: 0,
                }
            }),
            "minecraft:tipped_arrow" => self.item_id("minecraft:tipped_arrow").map(|item| {
                let extra = self.with_potion(0, "minecraft:water").unwrap_or(0);
                chunkwake_protocol::inventory::Stack {
                    item,
                    count: 1,
                    damage: 0,
                    extra,
                }
            }),
            _ => None,
        };
        arrow
    }

    /// Стрела из стопки: спектральная светит 10 секунд, зельевая несёт
    /// эффекты предмета ([`Self::tipped_effects`]), подбирается тот же предмет.
    pub(super) fn arm_arrow(&self, arrow: &mut crate::arrows::Arrow, ammo: Stack) {
        let one = Stack { count: 1, ..ammo };
        match self.item_name(ammo.item) {
            "minecraft:spectral_arrow" => {
                arrow.entity = Some("minecraft:spectral_arrow");
                arrow.pickup_item = Some(one);
                let glow = self.survival.effects.get("minecraft:glowing");
                arrow.arrow_effect = glow.map(|&id| (id, 0, 200));
            }
            "minecraft:tipped_arrow" => {
                arrow.entity = Some("minecraft:tipped_arrow");
                arrow.pickup_item = Some(one);
            }
            // Обычная с именем или данными возвращается такой же.
            "minecraft:arrow" if ammo.extra != 0 => arrow.pickup_item = Some(one),
            _ => {}
        }
    }

    /// `Arrow.doPostHurtEffects`: эффекты зелья с `potion_duration_scale`
    /// (1/8 у `tipped_arrow`). Пусто — стрела без зелья.
    pub(super) fn tipped_effects(&self, arrow: &crate::arrows::Arrow) -> Vec<survival::Effect> {
        let Some(item) = arrow
            .pickup_item
            .filter(|_| arrow.entity == Some("minecraft:tipped_arrow"))
        else {
            return Vec::new();
        };
        let mut effects = self.potion_effects(item.extra);
        for e in &mut effects {
            if e.duration > 0 {
                e.duration = (e.duration / 8).max(1);
            }
        }
        effects
    }

    /// `Arrow.updateColor` → `PotionContents.getColor`.
    pub(super) fn potion_color(&self, extra: u32) -> i32 {
        if let Some(own) = chunkwake_protocol::components::get(extra).potion_color {
            return own;
        }
        self.effects_color(&self.potion_effects(extra))
    }

    /// `PotionContents.getColorOptional`: смесь цветов видимых эффектов, без
    /// них — вода.
    pub(super) fn effects_color(&self, effects: &[survival::Effect]) -> i32 {
        const WATER: i32 = -13_083_194;
        let (mut sum, mut weight) = ([0; 3], 0);
        for e in effects.iter().filter(|e| e.particles) {
            let Some(color) = self.effect_name(e.id).and_then(survival::effect_color) else {
                continue;
            };
            let k = i32::from(e.amplifier) + 1;
            for (i, part) in sum.iter_mut().enumerate() {
                *part += k * (color >> (16 - 8 * i) & 255);
            }
            weight += k;
        }
        if weight == 0 {
            return WATER;
        }
        let [r, g, b] = sum.map(|v| v / weight);
        (255 << 24) | r << 16 | g << 8 | b
    }

    /// `ThrowableItemProjectile.setItem`: предмет, которым снаряд выглядит и
    /// который хранит (`Item`). Обычный не запоминается.
    pub(super) fn set_shot_item(&self, shot: &mut crate::arrows::Arrow, item: Stack) {
        use crate::arrows::ThrownKind as T;
        if matches!(shot.thrown_kind, Some(T::Potion | T::Lingering)) {
            shot.potion_extra = item.extra;
        }
        let plain = item.extra == 0 && self.item_name(item.item) == shot.entity_name();
        shot.pickup_item = (shot.thrown && !plain).then_some(Stack { count: 1, ..item });
    }

    /// `ProjectileItem.asProjectile`: снаряд предмета. `None` — предмет не
    /// летает.
    pub(super) fn item_shot(
        &self,
        st: Stack,
        at: [f64; 3],
        vel: [f64; 3],
    ) -> Option<crate::arrows::Arrow> {
        use crate::arrows::ThrownKind as T;
        let kind = match self.item_name(st.item) {
            "minecraft:arrow" | "minecraft:tipped_arrow" | "minecraft:spectral_arrow" => {
                let mut arrow = crate::arrows::Arrow::flight(at, vel, false);
                self.arm_arrow(&mut arrow, st);
                return Some(arrow);
            }
            "minecraft:firework_rocket" => {
                let mut rocket = self.new_rocket(st, at);
                rocket.vel = vel;
                rocket.angled = true;
                return Some(rocket);
            }
            "minecraft:snowball" => T::Snowball,
            "minecraft:ice_ball" => T::IceBall,
            "minecraft:egg" | "minecraft:blue_egg" | "minecraft:brown_egg" => T::Egg,
            "minecraft:splash_potion" => T::Potion,
            "minecraft:lingering_potion" => T::Lingering,
            "minecraft:experience_bottle" => T::Experience,
            "minecraft:fire_charge" => T::SmallFireball,
            "minecraft:wind_charge" => T::WindCharge,
            _ => return None,
        };
        let mut shot = crate::arrows::Arrow::flight(at, vel, true);
        shot.thrown_kind = Some(kind);
        self.set_shot_item(&mut shot, st);
        Some(shot)
    }

    pub(super) fn trident_type(&self) -> Option<i32> {
        self.survival.entity_types.get("minecraft:trident").copied()
    }

    /// `TridentItem.releaseUsing`: бросок с силой 2.5 и износ 1.
    /// `Some(Some(stack))` — в креативе предмет остался (с износом),
    /// `Some(None)` — в выживании стек израсходован, `None` — нельзя.
    pub(super) fn throw_trident(
        &self,
        uuid: Uuid,
        stack: Stack,
        creative: bool,
    ) -> Option<Option<Stack>> {
        let riptide = chunkwake_protocol::components::stack_level(stack.extra, "minecraft:riptide");
        if riptide > 0 {
            let (feet, yaw, pitch) = self.player_at(uuid)?;
            if !self.standing_in_water(feet) && !self.vars.weather().rain {
                return None;
            }
            let max = self.stack_max_damage(&stack);
            if max > 0 && stack.damage + 1 >= max {
                return None;
            }
            let unbreaking =
                chunkwake_protocol::components::stack_level(stack.extra, "minecraft:unbreaking");
            let mut damage = stack.damage;
            if unbreaking <= 0 || !rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1) {
                damage += 1;
            }
            let dir = crate::arrows::aim(yaw as f64, pitch as f64, 0.0);
            let strength = f64::from(riptide);
            if self.veto(Event::PlayerRiptide, uuid, || {
                let v = dir.map(|d| d * strength);
                format!(
                    "{} {} {}\n{}",
                    v[0],
                    v[1],
                    v[2],
                    self.slot_line(Some(stack))
                )
            }) {
                return None;
            }
            let up = if self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .is_some_and(|p| p.on_ground)
            {
                1.2
            } else {
                0.0
            };
            if let Some(entity) = self
                .hub
                .players
                .lock()
                .unwrap()
                .get(&uuid)
                .map(|p| p.entity_id)
            {
                self.hub.send(
                    None,
                    play::set_entity_motion(
                        self.ids.set_entity_motion,
                        entity,
                        [dir[0] * strength, dir[1] * strength + up, dir[2] * strength],
                    ),
                );
            }
            self.riptide_spin(uuid, feet, riptide);
            self.play_sound(
                None,
                "minecraft:item.trident.riptide_1",
                crate::sounds::PLAYERS,
                feet,
                1.0,
                1.0,
            );
            return Some((!creative).then_some(Stack { damage, ..stack }));
        }
        let max = self.stack_max_damage(&stack);
        if max > 0 && stack.damage + 1 >= max {
            return None;
        }
        let (feet, yaw, pitch) = self.player_at(uuid)?;
        let unbreaking =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:unbreaking");
        let mut damage = stack.damage;
        if unbreaking <= 0 || !rand::random::<u32>().is_multiple_of(unbreaking as u32 + 1) {
            damage += 1;
        }
        let pickup = Stack {
            count: 1,
            damage,
            ..stack
        };
        let dir = crate::arrows::aim(yaw as f64, pitch as f64, 0.0);
        let vel = crate::arrows::shoot(dir, 2.5, 1.0, rand::random());
        let mut arrow = crate::arrows::Arrow::flight(
            [feet[0], feet[1] + items::EYE_HEIGHT - 0.1, feet[2]],
            vel,
            false,
        );
        arrow.owner = Some(uuid);
        arrow.left_owner = false;
        arrow.base_damage = 8.0;
        arrow.trident = true;
        arrow.loyalty =
            chunkwake_protocol::components::stack_level(stack.extra, "minecraft:loyalty")
                .clamp(0, 127) as u8;
        arrow.trident_item = Some(pickup);
        arrow.creative_only = creative;
        // `TridentItem.releaseUsing`: отменённый `ProjectileLaunchEvent` —
        // трезубец остаётся в руке.
        let ty = self.trident_type()?;
        let id = self.hold_shot(arrow);
        let spend = self.launch_event(uuid, id, stack)?;
        if !self.release_shot(id, ty) {
            return None;
        }
        self.play_sound(
            None,
            "minecraft:item.trident.throw",
            crate::sounds::PLAYERS,
            feet,
            1.0,
            1.0,
        );
        // `setShouldConsume(false)`: трезубец остаётся целым.
        if !spend {
            return Some(Some(stack));
        }
        Some((!creative).then_some(Stack { damage, ..stack }))
    }

    /// `/summon minecraft:trident`: `Motion`, `item` и `DealtDamage`.
    pub(super) fn trident_shot(
        &self,
        pos: [f64; 3],
        vel: [f64; 3],
        nbt: Option<&Compound>,
    ) -> crate::arrows::Arrow {
        let mut arrow = crate::arrows::Arrow::flight(pos, vel, false);
        arrow.base_damage = 8.0;
        arrow.trident = true;
        if let Some(Tag::Compound(item)) = nbt.and_then(|n| n.get("item"))
            && let Some(stack) = crate::stack_nbt::from_nbt(item, |n| self.item_id(n))
        {
            arrow.loyalty =
                chunkwake_protocol::components::stack_level(stack.extra, "minecraft:loyalty")
                    .clamp(0, 127) as u8;
            arrow.trident_item = Some(stack);
        }
        if arrow.trident_item.is_none() {
            arrow.trident_item = self.item_id("minecraft:trident").map(|i| Stack::new(i, 1));
        }
        arrow.dealt_damage = matches!(
            nbt.and_then(|n| n.get("DealtDamage")),
            Some(Tag::Byte(b)) if *b != 0
        );
        arrow
    }

    /// Снаряд вида `kind` до запуска: общий для `/summon`, `World.spawnEntity`,
    /// `spawnArrow` и `launchProjectile`. `None` — это не снаряд.
    pub(crate) fn build_shot(
        &self,
        kind: &str,
        pos: [f64; 3],
        vel: [f64; 3],
        nbt: Option<&Compound>,
    ) -> Option<crate::arrows::Arrow> {
        use crate::arrows::ThrownKind as T;
        let thrown = |k: T| Some(self.thrown_shot(pos, vel, k, nbt));
        let mut shot = match kind {
            "minecraft:arrow" => Some(self.arrow_shot(pos, vel, "minecraft:arrow")),
            "minecraft:spectral_arrow" => {
                Some(self.arrow_shot(pos, vel, "minecraft:spectral_arrow"))
            }
            "minecraft:tipped_arrow" => Some(self.arrow_shot(pos, vel, "minecraft:tipped_arrow")),
            "minecraft:trident" => Some(self.trident_shot(pos, vel, nbt)),
            "minecraft:snowball" => thrown(T::Snowball),
            "minecraft:ice_ball" => thrown(T::IceBall),
            "minecraft:egg" => thrown(T::Egg),
            "minecraft:ender_pearl" => thrown(T::Pearl),
            "minecraft:splash_potion" => thrown(T::Potion),
            "minecraft:lingering_potion" => thrown(T::Lingering),
            "minecraft:experience_bottle" => thrown(T::Experience),
            "minecraft:small_fireball" => thrown(T::SmallFireball),
            "minecraft:fireball" => thrown(T::LargeFireball),
            "minecraft:wind_charge" => thrown(T::WindCharge),
            "minecraft:breeze_wind_charge" => thrown(T::WindCharge).map(|mut shot| {
                shot.entity = Some("minecraft:breeze_wind_charge");
                shot.blast = Some((explosions::BREEZE_WIND_RADIUS, false));
                shot
            }),
            "minecraft:shulker_bullet" => thrown(T::ShulkerBullet),
            "minecraft:llama_spit" => thrown(T::LlamaSpit).map(|mut shot| {
                shot.thrown = true;
                shot
            }),
            "minecraft:dragon_fireball" => thrown(T::DragonFireball),
            "minecraft:wither_skull" => thrown(T::WitherSkull).map(|mut shot| {
                let blue = nbt.and_then(|n| n.get("dangerous"));
                shot.dangerous = blue.and_then(entities::tag_num).unwrap_or(0.0) != 0.0;
                shot
            }),
            "minecraft:evoker_fangs" => thrown(T::Fangs).map(|mut shot| {
                let warmup = nbt.and_then(|n| n.get("Warmup"));
                // Отрицательный остаток — уже показавшийся клык.
                let left = warmup.and_then(entities::tag_num).unwrap_or(0.0) as i32;
                shot.life = left.max(0) as u16;
                shot.age = left.min(0).unsigned_abs() as _;
                shot
            }),
            "minecraft:firework_rocket" => Some(self.rocket_shot(pos, vel, nbt)),
            _ => None,
        }?;
        shot.owner = nbt.and_then(|n| entities::nbt_uuid(n.get("Owner")));
        // `AbstractHurtingProjectile.readAdditionalSaveData`: из NBT — и у
        // заряда ветра — разгон по умолчанию 0.1.
        if let Some(n) = nbt {
            let power = n.get("acceleration_power").and_then(entities::tag_num);
            shot.accel = Some(power.unwrap_or(crate::arrows::ACCEL));
        }
        // `AbstractArrow.pickup` без стрелка — `DISALLOWED`.
        if shot.trident || shot.entity.is_some() && shot.thrown_kind.is_none() {
            shot.unclaimed = shot.owner.is_none();
        }
        Some(shot)
    }

    /// Тип сущности снаряда в реестре.
    pub(super) fn shot_type(&self, name: &str) -> i32 {
        self.survival
            .entity_types
            .get(name)
            .copied()
            .unwrap_or(self.survival.arrow_entity_type)
    }

    pub(crate) fn summon_shot(&self, shot: crate::arrows::Arrow) -> i32 {
        self.launch(self.shot_type(shot.entity_name()), shot)
    }

    /// `launchProjectile`: снаряд ждёт, пока плагин его настроит.
    pub(crate) fn hold_plugin_shot(&self, shot: crate::arrows::Arrow) -> i32 {
        self.hold_shot(shot)
    }

    /// Отпустить снаряд `launchProjectile`; `false` — отменён или убран.
    pub(crate) fn release_plugin_shot(&self, id: i32) -> bool {
        let name = {
            let arrows = self.sim().arrows.lock().unwrap();
            arrows.get(&id).filter(|a| a.held).map(|a| a.entity_name())
        };
        name.is_some_and(|name| self.release_shot(id, self.shot_type(name)))
    }

    pub(super) fn launch(&self, entity_type: i32, arrow: crate::arrows::Arrow) -> i32 {
        let id = self.hold_shot(arrow);
        self.release_shot(id, entity_type);
        id
    }

    /// Снаряд до появления: он уже в мире, но не летит и клиентам не показан,
    /// поэтому плагин меняет его из события как настоящую сущность.
    pub(super) fn hold_shot(&self, mut arrow: crate::arrows::Arrow) -> i32 {
        let id = self.next_entity_id.fetch_add(1, Ordering::Relaxed);
        arrow.has_been_shot = true;
        arrow.held = true;
        self.sim().arrows.lock().unwrap().insert(id, arrow);
        id
    }

    /// Токен снаряда вместе со стрелком.
    pub(crate) fn shot_token(&self, id: i32) -> String {
        let shot = {
            let arrows = self.sim().arrows.lock().unwrap();
            arrows.get(&id).map(|a| (a.entity_name(), a.owner))
        };
        let Some((name, owner)) = shot else {
            return "-".into();
        };
        let owner = owner.map_or_else(|| "-".into(), |o| self.token_of(o.as_u128()));
        format!("{}|{owner}", self.object_token(id, name))
    }

    pub(crate) fn drop_shot(&self, id: i32) {
        self.sim().arrows.lock().unwrap().remove(&id);
    }

    /// `ProjectileLaunchEvent` при `addFreshEntity`, затем полёт. `false` —
    /// плагин отменил выстрел или сам убрал снаряд.
    pub(super) fn release_shot(&self, id: i32, entity_type: i32) -> bool {
        if self.entity_cancelled(Event::ProjectileLaunch, || self.shot_token(id)) {
            self.drop_shot(id);
            return false;
        }
        let (pos, owner) = {
            let mut arrows = self.sim().arrows.lock().unwrap();
            let Some(arrow) = arrows.get_mut(&id) else {
                return false;
            };
            arrow.held = false;
            (arrow.pos, arrow.owner)
        };
        // `Projectile.tick` посылает `PROJECTILE_SHOOT` один раз перед первым движением.
        if let Some(owner) = owner {
            self.emit_vibration_projectile(pos, "minecraft:projectile_shoot", owner, owner);
        } else {
            self.emit_vibration(pos, "minecraft:projectile_shoot");
        }
        self.mark_work();
        if let Some(packets) = self.arrow_spawn(id) {
            let range = self.tracking_range(entity_type);
            self.hub.spawn_tracked(Tracked { id, pos, range }, packets);
        }
        true
    }

    /// Снаряд без броска (`World.spawnEntity`, `/summon`): `Motion`, `Owner` и
    /// `Item` — из NBT, как при загрузке.
    pub(super) fn thrown_shot(
        &self,
        pos: [f64; 3],
        vel: [f64; 3],
        kind: crate::arrows::ThrownKind,
        nbt: Option<&Compound>,
    ) -> crate::arrows::Arrow {
        use crate::arrows::ThrownKind;
        let thrown = matches!(
            kind,
            ThrownKind::Snowball
                | ThrownKind::IceBall
                | ThrownKind::Egg
                | ThrownKind::Pearl
                | ThrownKind::Potion
                | ThrownKind::Lingering
                | ThrownKind::Experience
        );
        let mut shot = crate::arrows::Arrow::flight(pos, vel, thrown);
        shot.thrown_kind = Some(kind);
        if !thrown {
            shot.creative_only = true;
        }
        if kind == ThrownKind::SmallFireball {
            shot.base_damage = 5.0;
        }
        if thrown
            && let Some(Tag::Compound(item)) = nbt.and_then(|n| n.get("Item"))
            && let Some(stack) = crate::stack_nbt::from_nbt(item, |n| self.item_id(n))
        {
            self.set_shot_item(&mut shot, stack);
        }
        shot
    }

    /// `new FireworkRocketEntity(level, x, y, z, stack)`: взлетает почти
    /// отвесно, срок и взрывы берёт из предмета.
    pub(super) fn new_rocket(&self, stack: Stack, pos: [f64; 3]) -> crate::arrows::Arrow {
        let (flight, explosions) =
            chunkwake_protocol::components::fireworks(stack.extra).unwrap_or((1, 0));
        let sway = || (rand::random::<f64>() - rand::random::<f64>()) * 0.002297;
        let mut rocket = crate::arrows::Arrow::flight(pos, [sway(), 0.05, sway()], false);
        rocket.firework = true;
        rocket.creative_only = true;
        rocket.firework_item = Some(Stack { count: 1, ..stack });
        rocket.explosions = explosions.min(u8::MAX as usize) as u8;
        rocket.lifetime = crate::arrows::rocket_lifetime(flight, rand::random(), rand::random());
        rocket
    }

    /// `FireworkRocketEntity`: `FireworksItem` даёт заряд, `LifeTime` — срок.
    pub(super) fn rocket_shot(
        &self,
        pos: [f64; 3],
        vel: [f64; 3],
        nbt: Option<&Compound>,
    ) -> crate::arrows::Arrow {
        let item = match nbt.and_then(|n| n.get("FireworksItem")) {
            Some(Tag::Compound(c)) => crate::stack_nbt::from_nbt(c, |n| self.item_id(n)),
            _ => None,
        };
        let int = |key: &str| nbt.and_then(|n| n.get(key).and_then(Tag::as_i64));
        let (flight, explosions) = item
            .and_then(|s| chunkwake_protocol::components::fireworks(s.extra))
            .unwrap_or((1, 0));
        let mut rocket = crate::arrows::Arrow::flight(pos, vel, false);
        rocket.firework = true;
        rocket.creative_only = true;
        rocket.firework_item = item;
        rocket.explosions = explosions.min(u8::MAX as usize) as u8;
        rocket.angled = int("ShotAtAngle").is_some_and(|v| v != 0);
        rocket.life = int("Life").map_or(0, |v| v.clamp(0, i64::from(u16::MAX)) as u16);
        // `readAdditionalSaveData`: без `LifeTime` срок нулевой, и ракета из
        // `/summon` взрывается сразу. Срок по предмету — у запущенной.
        rocket.lifetime = match nbt {
            None => crate::arrows::rocket_lifetime(flight, rand::random(), rand::random()),
            Some(_) => int("LifeTime").map_or(0, |v| v.clamp(0, i64::from(u16::MAX)) as u16),
        };
        rocket
    }
}
