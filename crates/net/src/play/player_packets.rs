//! Инвентарь, здоровье и опыт клиенту.

use super::*;

#[own_unit]
impl PlayPlan {
    pub(super) async fn send_inventory(
        &self,
        conn: &mut Connection,
        inv: &mut Inventory,
    ) -> Result<(), NetError> {
        let state = inv.next_state();
        conn.send(&chunkwake_protocol::inventory::container_set_content(
            self.ids.container_set_content,
            chunkwake_protocol::inventory::PLAYER_WINDOW,
            state,
            &inv.slots,
            inv.carried,
        ))
        .await
    }

    /// Встроенная `/give <предмет> [количество]`: выдаёт предмет себе.
    ///
    /// Оставлена для тестов сессии; команда `/give` идёт через `Control::Give`.
    #[allow(dead_code)]
    pub(super) async fn give_self(&self, _inv: &mut Inventory, args: &str) -> serde_json::Value {
        let mut it = args.split_whitespace();
        let name = it.next().unwrap_or("");
        let name = name.split(['[', '{']).next().unwrap_or("");
        let name = if name.contains(':') {
            name.to_owned()
        } else {
            format!("minecraft:{name}")
        };
        let count = it.next().map_or(Ok(1), str::parse::<i32>);
        let (Some(&item), Ok(count @ 1..=MAX_GIVE)) = (self.survival.item_ids.get(&name), count)
        else {
            return serde_json::json!({
                "text": format!("Usage: /give <item> [1-{MAX_GIVE}]"),
                "color": "red",
            });
        };
        serde_json::json!({"text": format!("Gave {count} {name}"), "item": item})
    }

    pub(super) async fn send_slots(
        &self,
        conn: &mut Connection,
        inv: &mut Inventory,
        slots: &[usize],
    ) -> Result<(), NetError> {
        let mut out = Vec::new();
        for &s in slots {
            let state = inv.next_state();
            let stack: Slot = inv.slots[s];
            out.extend(
                self.hub
                    .frame(&chunkwake_protocol::inventory::container_set_slot(
                        self.ids.container_set_slot,
                        chunkwake_protocol::inventory::PLAYER_WINDOW,
                        state,
                        s as i16,
                        stack,
                    )),
            );
        }
        if out.is_empty() {
            return Ok(());
        }
        conn.send_frames(&out).await
    }

    /// Клиенту — здоровье в масштабе `setHealthScale`, если он задан.
    pub(super) async fn send_health(
        &self,
        conn: &mut Connection,
        v: &Vitals,
    ) -> Result<(), NetError> {
        let health = match v.health_scale {
            Some(scale) => v.health * scale / v.max_health.max(1e-3),
            None => v.health,
        };
        conn.send(&chunkwake_protocol::inventory::set_health(
            self.ids.set_health,
            health,
            v.food,
            v.saturation,
        ))
        .await
    }

    /// Подменить клиенту максимум здоровья (`CraftPlayer.injectScaledMaxHealth`).
    pub(super) async fn send_max_health(
        &self,
        conn: &mut Connection,
        entity: i32,
        max: f64,
    ) -> Result<(), NetError> {
        let Some(&id) = self.survival.attributes.get("minecraft:max_health") else {
            return Ok(());
        };
        conn.send(&chunkwake_protocol::inventory::update_attribute(
            self.ids.update_attributes,
            entity,
            id,
            max,
            &[],
        ))
        .await
    }

    /// `LivingEntity.setAbsorptionAmount` для игрока: обновляет жёлтые
    /// сердца у себя и наблюдателей (`DATA_PLAYER_ABSORPTION_ID`).
    pub(super) async fn send_absorption(
        &self,
        conn: &mut Connection,
        me: &Online,
        v: &Vitals,
    ) -> Result<(), NetError> {
        let packet = chunkwake_protocol::inventory::set_entity_absorption(
            self.ids.set_entity_data,
            me.entity_id,
            v.absorption,
        );
        conn.send(&packet).await?;
        self.hub.send(Some(me.entry.uuid), packet);
        Ok(())
    }
}
