//! Поля мобов для API плагинов, которых нет среди простых `cw.*`.

use crate::mobs::{Mob, Species, WeatherState};
use chunkwake_world::nbt::{Compound, Tag};
use uuid::Uuid;

use crate::play::commands::snbt::number;

pub(in crate::play) fn write_mob_extra(m: &Mob, c: &mut Compound) {
    let mut put = |key: &str, tag: Tag| {
        c.insert(key.into(), tag);
    };
    put(
        "cw.from_bucket",
        Tag::Byte(i8::from(m.from_bucket || m.sulfur.from_bucket)),
    );
    if let Some(beam) = m.crystal_beam {
        put("cw.beam_target", Tag::IntArray(beam.to_vec()));
    }
    put("cw.show_bottom", Tag::Byte(i8::from(!m.crystal_no_bottom)));
    put("cw.piglin_dancing", Tag::Byte(i8::from(m.piglin_dancing)));
    put(
        "cw.piglin_charging",
        Tag::Byte(i8::from(m.crossbow_charging)),
    );
    put("cw.wither_invul", Tag::Int(m.wither_invul));
    put("cw.weather_state", Tag::Int(m.weather_state.id()));
    put("cw.next_weather_age", Tag::Long(m.next_weather_age));
    put(
        "cw.warden_anger",
        Tag::List(
            m.warden_anger
                .iter()
                .map(|(u, a)| Tag::String(format!("{} {a}", Uuid::from_u128(*u))))
                .collect(),
        ),
    );
    put(
        "cw.sniffer_explored",
        Tag::IntArray(m.sniffer_explored.iter().flatten().copied().collect()),
    );
    if let Some(head) = m.caravan_head {
        put("cw.caravan_head", Tag::Int(head));
    }
    if let Some(tail) = m.caravan_tail {
        put("cw.caravan_tail", Tag::Int(tail));
    }
}

pub(in crate::play) fn read_mob_extra(m: &mut Mob, patch: &Compound) {
    let flag = |key: &str| patch.get(key).and_then(number).map(|v| v != 0.0);
    if let Some(v) = flag("cw.from_bucket") {
        m.from_bucket = v;
        if m.species == Species::SulfurCube {
            m.sulfur.from_bucket = v;
        }
    }
    // Пустой массив убирает луч.
    if let Some(Tag::IntArray(p)) = patch.get("cw.beam_target") {
        m.crystal_beam = <[i32; 3]>::try_from(p.as_slice()).ok();
    }
    if let Some(v) = flag("cw.show_bottom") {
        m.crystal_no_bottom = !v;
    }
    if let Some(dancing) = flag("cw.piglin_dancing").filter(|&v| v != m.piglin_dancing) {
        // `Piglin.setDancing`: память о празднике без срока.
        m.piglin_dancing = dancing;
        m.mood.feast = dancing.then(|| (m.pos.map(f64::floor), u32::MAX));
    }
    m.crossbow_charging = flag("cw.piglin_charging").unwrap_or(m.crossbow_charging);
    if let Some(v) = patch.get("cw.wither_invul").and_then(number) {
        m.wither_invul = (v as i32).max(0);
    }
    if let Some(v) = patch.get("cw.weather_state").and_then(number) {
        m.weather_state = [
            WeatherState::Unaffected,
            WeatherState::Exposed,
            WeatherState::Weathered,
            WeatherState::Oxidized,
        ][(v as i64).clamp(0, 3) as usize];
    }
    if let Some(v) = patch.get("cw.next_weather_age").and_then(number) {
        m.next_weather_age = v as i64;
    }
    // `uuid злость`: ноль и меньше забывает подозреваемого.
    if let Some(Tag::String(entry)) = patch.get("cw.warden_anger_set")
        && let Some((who, anger)) = entry.split_once(' ')
        && let (Ok(who), Ok(anger)) = (Uuid::parse_str(who), anger.parse::<i32>())
    {
        set_warden_anger(m, who.as_u128(), anger);
    }
    if let Some(Tag::IntArray(flat)) = patch.get("cw.sniffer_explored") {
        m.sniffer_explored = flat
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .take(20)
            .collect();
    }
}

/// `Warden.setAnger`: заменить уровень, а не прибавить.
pub(in crate::play) fn set_warden_anger(m: &mut Mob, who: u128, anger: i32) {
    m.warden_clear_anger(who);
    if anger > 0 {
        m.warden_increase_anger(who, anger as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_anger_replaces_and_clears() {
        let mut m = Mob::new(Species::Warden, [0.0; 3], 1);
        set_warden_anger(&mut m, 7, 100);
        set_warden_anger(&mut m, 7, 40);
        assert_eq!(m.warden_anger_for(7), 40);
        assert_eq!(m.warden_highest_anger, 40);
        set_warden_anger(&mut m, 7, 0);
        assert!(m.warden_anger.is_empty());
    }

    #[test]
    fn absorption_is_spent_before_health() {
        let mut m = Mob::new(Species::Cow, [0.0; 3], 1);
        m.absorption = 3.0;
        m.invulnerable_duration = 40;
        let health = m.health;
        crate::mobs::hurt(&mut m, 5.0, crate::mobs::Source::default(), 0.0);
        assert_eq!(m.absorption, 0.0);
        assert_eq!(m.health, health - 2.0);
        assert_eq!(m.invulnerable, 40);
    }

    #[test]
    fn saturated_damage_window_follows_duration() {
        let mut v = chunkwake_mechanics::survival::Vitals::default();
        v.invulnerable_duration = 40;
        assert_eq!(v.damage_cooldown(4.0), Some(4.0));
        assert_eq!(v.damage_cooldown(4.0), None);
    }

    #[test]
    fn invulnerable_wither_takes_no_damage() {
        let mut m = Mob::new(Species::Wither, [0.0; 3], 1);
        let mut patch = Compound::new();
        patch.insert("cw.wither_invul".into(), Tag::Int(220));
        read_mob_extra(&mut m, &patch);
        let health = m.health;
        let source = crate::mobs::Source::default();
        assert_eq!(crate::mobs::hurt(&mut m, 50.0, source, 0.0), None);
        assert_eq!(m.health, health);
    }

    #[test]
    fn extra_fields_survive_round_trip() {
        let mut m = Mob::new(Species::Sniffer, [0.0; 3], 1);
        m.sniffer_explored = vec![[1, 2, 3], [4, 5, 6]];
        m.weather_state = WeatherState::Weathered;
        let mut c = Compound::new();
        write_mob_extra(&m, &mut c);
        let mut back = Mob::new(Species::Sniffer, [0.0; 3], 1);
        read_mob_extra(&mut back, &c);
        assert_eq!(back.sniffer_explored, m.sniffer_explored);
        assert_eq!(back.weather_state, WeatherState::Weathered);
    }
}
