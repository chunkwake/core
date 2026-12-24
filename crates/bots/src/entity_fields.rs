//! Проверка `set_entity_data` глазами клиента ванили.
//!
//! Клиент отключается с «Invalid entity data item type», если номер поля и тип
//! значения не совпадают с его таблицей (`SynchedEntityData.assignValue`). Бот
//! сверяется с той же таблицей (`data/entity_fields.json`, её выгружает
//! `java/tools/audit/EntityFields.java`) и тоже рвёт соединение.

use chunkwake_protocol::Reader;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Тип сущности и id сериализатора каждого поля; место в списке — id типа.
static TABLE: LazyLock<Vec<(String, Vec<i32>)>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/entity_fields.json")).expect("entity_fields.json")
});

/// Id типа по имени (`minecraft:player`).
pub fn type_id(name: &str) -> Option<i32> {
    TABLE
        .iter()
        .position(|(known, _)| known == name)
        .map(|i| i as i32)
}

/// Имя типа по id.
pub fn type_name(id: i32) -> Option<&'static str> {
    TABLE.get(id as usize).map(|(name, _)| name.as_str())
}

/// Что лежит в значении; `None` — разбор дальше не ведём (компоненты
/// предмета, данные частицы, профиль).
fn skip(r: &mut Reader, serializer: i32) -> Result<Option<()>, String> {
    let e = |e| format!("{e:?}");
    match serializer {
        0 => drop(r.u8().map_err(e)?),
        1 | 12 | 14 | 15 | 19..=32 | 35..=38 | 42 | 43 => drop(r.var_int().map_err(e)?),
        2 => drop(r.var_long().map_err(e)?),
        3 => drop(r.f32().map_err(e)?),
        4 => drop(r.string(32767).map_err(e)?),
        5 => drop(chunkwake_protocol::text::read_component(r).map_err(e)?),
        6 => {
            if flag(r)? {
                chunkwake_protocol::text::read_component(r).map_err(e)?;
            }
        }
        7 => {
            if r.var_int().map_err(e)? > 0 {
                r.var_int().map_err(e)?;
                let (added, removed) = (r.var_int().map_err(e)?, r.var_int().map_err(e)?);
                if added != 0 {
                    return Ok(None);
                }
                for _ in 0..removed {
                    r.var_int().map_err(e)?;
                }
            }
        }
        8 => drop(flag(r)?),
        9 | 39 => drop(r.bytes(12).map_err(e)?),
        10 => drop(r.i64().map_err(e)?),
        11 => {
            if flag(r)? {
                r.i64().map_err(e)?;
            }
        }
        13 => {
            if flag(r)? {
                r.bytes(16).map_err(e)?;
            }
        }
        18 => {
            for _ in 0..3 {
                r.var_int().map_err(e)?;
            }
        }
        17 if r.remaining().first() == Some(&0) => drop(r.u8().map_err(e)?),
        33 => {
            if flag(r)? {
                r.string(32767).map_err(e)?;
                r.i64().map_err(e)?;
            }
        }
        40 => drop(r.bytes(16).map_err(e)?),
        16 | 17 | 34 | 41 => return Ok(None),
        other => return Err(format!("нет сериализатора {other}")),
    }
    Ok(Some(()))
}

/// Логическое значение: ваниль пишет только 0 и 1, другое — съехавший разбор.
fn flag(r: &mut Reader) -> Result<bool, String> {
    match r.u8().map_err(|e| format!("{e:?}"))? {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(format!("логическое значение {other}")),
    }
}

/// Сверяет поля пакета (после id сущности) с таблицей её типа.
pub fn check(kind: i32, r: &mut Reader) -> Result<(), String> {
    let Some((name, fields)) = TABLE.get(kind as usize) else {
        return Err(format!("неизвестный тип сущности {kind}"));
    };
    loop {
        let index = r.u8().map_err(|e| format!("{name}: {e:?}"))?;
        if index == 0xff {
            break;
        }
        let got = r.var_int().map_err(|e| format!("{name}: {e:?}"))?;
        match fields.get(index as usize) {
            None => return Err(format!("{name}: поля {index} нет")),
            Some(want) if *want != got => {
                return Err(format!("{name}: поле {index} — тип {got}, а не {want}"));
            }
            Some(_) => {}
        }
        match skip(r, got).map_err(|e| format!("{name}: поле {index}: {e}"))? {
            Some(()) => {}
            None => return Ok(()),
        }
    }
    if r.remaining().is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: {} лишних байт", r.remaining().len()))
    }
}

/// Типы сущностей, о которых сервер рассказал клиенту.
#[derive(Default)]
pub struct Known(HashMap<i32, i32>);

impl Known {
    pub fn add(&mut self, entity: i32, kind: i32) {
        self.0.insert(entity, kind);
    }

    pub fn remove(&mut self, entity: i32) {
        self.0.remove(&entity);
    }

    /// `handleUpdateAttributes`: атрибуты бывают только у живых — у них поле 9
    /// это здоровье, а полей не меньше пятнадцати.
    pub fn check_attributes(&self, body: &[u8]) -> Result<(), String> {
        let entity = Reader::new(body).var_int().map_err(|e| format!("{e:?}"))?;
        match self
            .0
            .get(&entity)
            .and_then(|kind| TABLE.get(*kind as usize))
        {
            Some((name, fields)) if fields.len() < 15 || fields[9] != 3 => {
                Err(format!("{name}: атрибуты у неживой сущности"))
            }
            _ => Ok(()),
        }
    }

    /// Поля незнакомой сущности клиент пропускает молча.
    pub fn check(&self, body: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(body);
        let entity = r.var_int().map_err(|e| format!("{e:?}"))?;
        match self.0.get(&entity) {
            Some(kind) => check(*kind, &mut r),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chunkwake_protocol::play::{Meta, entity_meta};

    /// Тело `set_entity_data` без номера пакета и сущности.
    fn fields(fields: &[(u8, Meta)]) -> Vec<u8> {
        entity_meta(0, 0, fields)[2..].to_vec()
    }

    #[test]
    fn villager_data_lives_after_the_unhappy_counter() {
        let kind = type_id("minecraft:villager").unwrap();
        let data = Meta::VillagerData {
            kind: 2,
            profession: 0,
            level: 1,
        };
        let good = fields(&[
            (16, Meta::Bool(false)),
            (19, data.clone()),
            (20, Meta::Bool(true)),
        ]);
        assert_eq!(check(kind, &mut Reader::new(&good)), Ok(()));
        let bad = fields(&[(18, data)]);
        assert!(check(kind, &mut Reader::new(&bad)).is_err());
    }

    #[test]
    fn carried_block_is_one_number() {
        let kind = type_id("minecraft:enderman").unwrap();
        for state in [None, Some(7), Some(20_000)] {
            let body = fields(&[(16, Meta::OptBlockState(state)), (17, Meta::Bool(true))]);
            assert_eq!(check(kind, &mut Reader::new(&body)), Ok(()), "{state:?}");
        }
    }
}
