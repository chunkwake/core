//! Интерфейсы к плагинам и хранилищу.

use super::*;

/// Ответ плагинов в блокирующем потоке (`spawn_blocking`), не в задаче рантайма.
pub(crate) fn block_on_reply(rx: oneshot::Receiver<String>, timeout: Duration) -> Option<String> {
    let rt = tokio::runtime::Handle::try_current().ok()?;
    rt.block_on(async { tokio::time::timeout(timeout, rx).await.ok()?.ok() })
}

/// Хуки плагинов (реализует JVM-мост). Вызовы не блокируют: события уходят
/// в поток плагинов, ответы на отменяемые приходят через `oneshot`.
pub trait PluginHooks: Send + Sync {
    /// Вход игрока; сообщение о входе рассылают плагины.
    fn join(&self, uuid: Uuid, name: &str);
    /// Выход игрока. Ответ приходит, когда `PlayerQuitEvent` отработал:
    /// сохранять игрока раньше нельзя. `None` — ждать нечего.
    fn quit(&self, uuid: Uuid) -> Option<oneshot::Receiver<()>>;
    /// Ломка блока с опытом `exp`; `None` — слушателей нет, ждать нечего.
    /// Ответ: 1 — отменено, иначе `опыт << 2`, бит 2 — без дропа.
    fn block_break(&self, uuid: Uuid, pos: [i32; 3], exp: i32) -> Option<oneshot::Receiver<i32>>;
    /// Команда без `/`; `true` — команда известна плагинам.
    fn command(&self, uuid: Uuid, line: &str) -> oneshot::Receiver<bool>;
    /// Тик сервера (20/с).
    fn tick(&self, duration_ms: f64);
    /// Есть ли у плагинов слушатели события.
    fn listens(&self, kind: Event) -> bool;
    /// Событие с ответом (формат — в [`Event`]); `None` — слушателей нет.
    fn event(&self, kind: Event, uuid: Uuid, arg: String) -> Option<oneshot::Receiver<String>>;
    /// Асинхронное событие Paper (`AsyncPlayerPreLoginEvent`): вне потока
    /// плагинов, чтобы долгий обработчик (база данных) не останавливал тик.
    fn event_async(
        &self,
        kind: Event,
        uuid: Uuid,
        arg: String,
    ) -> Option<oneshot::Receiver<String>> {
        self.event(kind, uuid, arg)
    }
    /// Мы внутри вызова плагина (поток плагинов ждёт нас): событие тогда
    /// исполняет [`Self::event_here`], очередь до него не дойдёт.
    fn on_plugin_thread(&self) -> bool {
        false
    }
    /// Вложенное событие на месте, как в Paper: `entity.damage()` плагина
    /// вызывает `EntityDamageEvent` до своего возврата.
    fn event_here(&self, _kind: Event, _uuid: Uuid, _arg: String) -> String {
        String::new()
    }

    /// Есть ли подписчики ProtocolLib на clientbound-пакеты.
    fn packet_events(&self) -> bool {
        false
    }

    /// Clientbound-пакет: `Some(data)` - отправить (возможно изменённые),
    /// `None` - пакет отменён плагином.
    fn packet(&self, _uuid: Uuid, _name: &str, data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }

    /// Дождаться конца идущей задачи плагина, не дольше `max`.
    fn settle(&self, _max: std::time::Duration) {}

    /// Номер задачи, которую поток плагинов исполняет сейчас; 0 — свободен.
    fn job(&self) -> u64 {
        0
    }

    /// `/jfr start`: запуск записи Java Flight Recorder во встроенной JVM.
    fn jfr_start(&self) -> Result<(), String> {
        Err("Java runtime is not available".into())
    }

    /// `/jfr stop`: остановка записи, путь к файлу для показа игроку.
    fn jfr_stop(&self) -> Result<String, String> {
        Err("Java runtime is not available".into())
    }
}

/// Сохранённые игроки (`playerdata`): чтение при входе, запись при выходе.
pub trait PlayerSource: Send + Sync {
    fn load_player(&self, uuid: Uuid) -> Option<PlayerSave>;
    fn schedule_save(&self);
}

/// Источник сохранённых чанков. Измерение задаётся ключом (`minecraft:the_nether`).
pub trait ChunkSource: Send + Sync {
    /// Создан динамический мир: хранилищу нужен шаблон столбца и нижняя
    /// граница измерения для чтения и записи его регионов.
    fn register_dimension(&self, _dimension: &str, _template: ChunkColumn, _min_y: i32) {}
    /// Какие чанки региона записаны в файл.
    fn saved_chunks_in(&self, dimension: &str, rx: i32, rz: i32) -> Result<RegionBits, String>;
    /// Чанк с диска; пусто — его там нет или он недогенерирован. Чанк без
    /// света приходит с соседями по региону: по одному их не осветить.
    fn load_chunk_in(&self, dimension: &str, x: i32, z: i32) -> Result<Vec<LoadedChunk>, String>;
    /// Чанки региона из `among`, в чьих данных встречается `needle`.
    fn chunks_with_in(
        &self,
        dimension: &str,
        region: (i32, i32),
        among: &RegionBits,
        needle: &str,
    ) -> Result<Vec<(i32, i32)>, String>;
    /// Корни NBT чанков `entities/*.mca` региона.
    fn load_entities_in(
        &self,
        dimension: &str,
        rx: i32,
        rz: i32,
    ) -> Result<Vec<StoredEntities>, String>;
}
