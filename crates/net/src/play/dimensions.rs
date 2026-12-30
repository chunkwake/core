//! Измерения и текущее измерение задачи.

use super::*;
pub use crate::dimension::*;

thread_local! {
    /// Измерение, в котором идёт синхронная работа этого потока: запись в
    /// чужое измерение, задание генерации, пачка света.
    pub(super) static DIM_OVERRIDE: std::cell::Cell<Option<Dimension>> = const { std::cell::Cell::new(None) };
}

tokio::task_local! {
    /// Измерение сессии игрока: всё, что сессия читает и пишет, идёт в его
    /// мир, а не в общее активное измерение тика.
    pub(super) static SESSION_DIM: std::cell::Cell<Dimension>;
}

/// Измерение тика на этом потоке (`with_dim`), если оно задано.
pub(super) fn tick_dim() -> Option<Dimension> {
    DIM_OVERRIDE.with(|c| c.get())
}

/// Выполнить `f` в измерении `dim` на этом потоке.
/// Регион 8x8 чанков (как в регионном тике сущностей).
pub(super) fn block_region(pos: [i32; 3]) -> (i32, i32) {
    ((pos[0] >> 4) >> 3, (pos[2] >> 4) >> 3)
}

/// Folia-режим: правки блоков вне текущего региона складываются в очередь
/// воркера и применяются после параллельной фазы в порядке регионов.
pub(super) struct FoliaEditCtx {
    pub(super) region: (i32, i32),
    pub(super) queue: Vec<([i32; 3], u32)>,
}

thread_local! {
    /// Поток ставит блоки по одному вызову плагина: свет откладывается в пачку.
    pub(super) static DEFER_LIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn folia_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_FOLIA").as_deref() == Ok("1"))
}

/// Измерения тикаются одновременно: `CHUNKWAKE_PARALLEL_DIMS=1`.
///
/// Спрашивается один раз: `env::var` — это скан окружения и аллокация
/// `String`, а тик идёт двадцать раз в секунду.
pub(super) fn parallel_dims() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CHUNKWAKE_PARALLEL_DIMS").as_deref() == Ok("1"))
}

pub(crate) fn with_dim<R>(dim: Dimension, f: impl FnOnce() -> R) -> R {
    let _inside = enter_dim(dim);
    f()
}

/// Возвращает прежнее измерение потока, когда уходит из области видимости.
#[must_use]
pub(crate) struct InDim(Option<Dimension>);

impl Drop for InDim {
    fn drop(&mut self) {
        DIM_OVERRIDE.with(|c| c.set(self.0));
    }
}

/// [`with_dim`] до конца области видимости: удобно в теле цикла по целям.
pub(crate) fn enter_dim(dim: Dimension) -> InDim {
    InDim(DIM_OVERRIDE.with(|c| c.replace(Some(dim))))
}

#[own_unit]
impl PlayPlan {
    /// Измерение текущей работы: переопределение потока, затем сессия
    /// игрока, затем общее измерение тика.
    pub(super) fn active_dim(&self) -> Dimension {
        if let Some(dim) = DIM_OVERRIDE.with(|c| c.get()) {
            return dim;
        }
        if let Ok(dim) = SESSION_DIM.try_with(|c| c.get()) {
            return dim;
        }
        Dimension::from_slot(self.active.load(Ordering::Acquire))
    }

    pub(super) fn border_at(&self, now: i64) -> commands::state::WorldBorder {
        self.vars.border_at(self.active_dim(), now)
    }

    /// Текущее активное измерение (для `execute in` и плагинов).
    pub fn active_dimension(&self) -> Dimension {
        self.active_dim()
    }

    /// Переключает измерение работы потока (`execute in <измерение>`): оно
    /// важнее измерения сессии, поэтому команда игрока действительно уходит
    /// в другой мир. Вернуть прежнее — [`Self::restore_dimension_override`].
    pub fn set_active_dimension(&self, dim: Dimension) {
        if self.dims.contains_key(&dim) {
            DIM_OVERRIDE.with(|c| c.set(Some(dim)));
        }
    }

    /// Текущее переопределение измерения потока (до `execute in`).
    pub fn dimension_override(&self) -> Option<Dimension> {
        DIM_OVERRIDE.with(|c| c.get())
    }

    /// Возвращает переопределение, снятое [`Self::dimension_override`].
    pub fn restore_dimension_override(&self, dim: Option<Dimension>) {
        DIM_OVERRIDE.with(|c| c.set(dim));
    }

    /// Ключи всех включённых измерений — их объявляют клиенту и открывают
    /// каталоги регионов.
    pub fn dimension_keys(&self) -> Vec<String> {
        self.dims
            .iter()
            .filter(|(dim, state)| {
                !matches!(dim, Dimension::Custom(_))
                    || state.enabled.load(std::sync::atomic::Ordering::Acquire)
            })
            .map(|(d, _)| d.key().to_owned())
            .collect()
    }

    /// Измерения с шаблоном столбца и нижней границей: хранилищу нужно знать
    /// число секций каждого измерения, чтобы читать и писать его регионы.
    pub fn dimension_layouts(&self) -> Vec<(Dimension, ChunkColumn, i32)> {
        self.dims
            .iter()
            .filter(|(dim, state)| {
                !matches!(dim, Dimension::Custom(_))
                    || state.enabled.load(std::sync::atomic::Ordering::Acquire)
            })
            .map(|(d, s)| (*d, s.template.clone(), s.min_y))
            .collect()
    }

    /// Есть ли измерение.
    pub fn has_dimension(&self, dim: Dimension) -> bool {
        self.dims.contains_key(&dim)
    }

    /// `WorldCreator.createWorld`: занять предвыделенный слот нужного
    /// окружения, очистить его, собрать генератор и вернуть ключ измерения
    /// (`minecraft:<name>`). `None` — слоты кончились или генератор не собрался.
    ///
    /// `seed == None` — стабильный производный сид из имени. Мир, который уже
    /// есть на диске, сохраняет свой сид. Сами миры после перезапуска не
    /// поднимаются: их, как в Paper, создаёт плагин — вместе с генератором.
    pub fn create_world(&self, options: &DynamicWorldOptions) -> Option<String> {
        let saved = self
            .world_dir
            .as_ref()
            .map(|dir| saved_world_options(dir, options));
        let fresh = self
            .world_dir
            .as_ref()
            .is_some_and(|dir| !dynamic_world_dir(dir, &options.name).is_dir());
        let options = saved.as_ref().unwrap_or(options);
        // Повторный `WorldCreator` отдаёт живой мир: его правила не трогаем.
        let loaded = self.sky_homes();
        let key = create_dynamic_world(&self.dims, self.dynamic_factory.as_ref(), options)?;
        if fresh {
            self.vars.forget_world_spawn(&key);
        }
        // Хранилище должно узнать шаблон и высоту нового измерения до того,
        // как генератор попросит регион (у Ада и Края они свои).
        if let Some(dim) = Dimension::from_key(&key)
            && let Some(state) = self.dims.get(&dim)
            && let Some(source) = self.source.get()
        {
            source.register_dimension(dim.key(), state.template.clone(), state.min_y);
        }
        if let Some(dir) = self.world_dir.as_ref()
            && let Some(state) = Dimension::from_key(&key).and_then(|dim| self.dims.get(&dim))
        {
            save_dynamic_world(dir, &key, state);
        }
        if let Some(dim) = Dimension::from_key(&key).filter(|dim| !loaded.contains(dim)) {
            self.open_sky(dim);
        }
        Some(key)
    }

    /// `Bukkit.unloadWorld`: погасить динамический мир и освободить слот.
    pub fn unload_world(&self, key: &str) -> bool {
        let Some(dim) = Dimension::from_key(key) else {
            return false;
        };
        let Dimension::Custom(slot) = dim else {
            return false;
        };
        let Some(state) = self.dims.get(&dim) else {
            return false;
        };
        if custom_is_pack(slot) {
            return false;
        }
        self.close_sky(dim);
        state.disable_custom();
        clear_custom_name(slot);
        clear_plugin_generator(key);
        true
    }

    /// `SpawnInfo` для измерения: клиент по нему понимает, куда попал.
    pub(super) fn dimension_spawn(
        &self,
        uuid: Uuid,
        dim: Dimension,
        login: &Login,
    ) -> chunkwake_protocol::play::SpawnInfo {
        let mut spawn = login.spawn.clone();
        spawn.dimension = dim.key().to_owned();
        spawn.last_death = self.last_deaths.lock().unwrap().get(&uuid).cloned();
        if let Some(&id) = self.dimension_types.get(&dim) {
            spawn.dimension_type = id;
        }
        spawn
    }
}
