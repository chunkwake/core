package dev.chunkwake.bridge;

import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.LifecycleEvent;
import io.papermc.paper.plugin.lifecycle.event.handler.LifecycleEventHandler;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.command.brigadier.Commands;
import java.io.File;
import java.util.ArrayList;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.logging.Level;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Bukkit;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.command.Command;
import org.bukkit.command.CommandException;
import org.bukkit.command.CommandMap;
import org.bukkit.command.CommandSender;
import org.bukkit.command.ConsoleCommandSender;
import org.bukkit.command.PluginCommand;
import org.bukkit.command.PluginCommandYamlParser;
import org.bukkit.command.SimpleCommandMap;
import org.bukkit.entity.Player;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.PluginManager;
import org.bukkit.plugin.SimplePluginManager;
import org.bukkit.plugin.java.JavaPlugin;
import org.bukkit.scheduler.BukkitScheduler;

/** {@link Server} поверх Rust-ядра. Всё вызывается в потоке плагинов. */
final class ChunkwakeServer implements ServerExtras {
    static final String VERSION = "26.4.1";

    final Server api = new org.bukkit.craftbukkit.CraftServer(this);
    final Logger logger = Logger.getLogger("Chunkwake");
    private final Scheduler scheduler = new Scheduler();
    private final FoliaSchedulers folia = new FoliaSchedulers(scheduler);
    final PluginManagerImpl plugins = new PluginManagerImpl(this);
    private final SimpleCommandMap commands = new SimpleCommandMap(api, new LinkedHashMap<>());
    private final SpigotImpl spigot = new SpigotImpl();
    /**
     * Настоящий {@link SimplePluginManager}: Paper-овский фасад, который
     * делегирует всё в {@link #plugins}, но хранит поля прав
     * (`permissions`, `defaultPerms`, `permSubs`, `defSubs`), которые
     * подменяет LuckPerms (`PermissibleInjector`/`InjectorPermissionMap`).
     */
    final SimplePluginManager simple = new SimplePluginManager(api, commands);
    /** `/help`: темы по командам, пересобираются после загрузки плагинов. */
    private final HelpMapImpl help = new HelpMapImpl();
    /** Каталог плагинов: его заново читает `/reload`. */
    private File pluginsDir;
    /** Права `bukkit.*` зарегистрированы. */
    private boolean corePermissions;
    /** ViaVersion из `plugins/` как библиотека (см. {@link ViaLoader}). */
    private final ViaLoader via = new ViaLoader();
    /** Загрузчики плагинов, которые видят классы друг друга. */
    private final PluginClassGroup classGroup = new PluginClassGroup(logger);
    final Map<UUID, PlayerImpl> online = new LinkedHashMap<>();
    final ConsoleCommandSender console = Stub.of(ConsoleCommandSender.class, new Console(this));
    /** Оверворлд: события без мира (тик блоков и мобов) идут сюда. */
    final WorldImpl overworld = new WorldImpl(this, WorldImpl.OVERWORLD);
    final World world = overworld.api;
    /** Главный счётчик — состояние Rust; {@link #getScoreboardManager()}. */
    private final ScoreboardManagerImpl scoreboards = new ScoreboardManagerImpl(this);
    /** Файловые списки банов `banned-players.json`/`banned-ips.json`. */
    private final java.util.Map<org.bukkit.BanList.Type, BanListImpl> banLists =
            new java.util.EnumMap<>(org.bukkit.BanList.Type.class);
    /** Миры по ключу измерения, порядок как у Paper: оверворлд, Ад, Край. */
    private volatile Map<String, WorldImpl> worlds;
    /** Прежний набор: плагин хранит {@code World} и сравнивает его с {@code player.getWorld()}. */
    private Map<String, WorldImpl> knownWorlds = Map.of();
    private final Metadata metadata = new Metadata();
    private final Thread mainThread = Thread.currentThread();
    /** Каталог мира: его читают плагины (BlueMap разбирает регионы сам). */
    private final java.nio.file.Path levelDirectory;

    ChunkwakeServer(java.nio.file.Path levelDirectory) {
        this.levelDirectory = levelDirectory;
        // Paper: SimplePluginManager — фасад, реальная работа в paperPluginManager.
        this.simple.paperPluginManager = this.plugins.api;
        // Как CraftServer: создание сервера делает его доступным через
        // `Bukkit.getServer()`. Важно для `PermissibleBase` игрока (он сразу
        // читает default-права через сервер) и для тестов.
        if (Bukkit.getServer() == null) {
            Bukkit.setServer(api);
        }
        // `CraftServer.commandMap`: Lamp/revxrsal (FancyHolograms и др.)
        // читает это поле рефлексией из `Bukkit.getServer().getClass()`.
        if (api instanceof org.bukkit.craftbukkit.CraftServer craft) {
            craft.bindCommandMap(this.commands);
        }
    }

    java.nio.file.Path levelDirectory() {
        return levelDirectory;
    }

    Metadata metadata() {
        return metadata;
    }

    /** Миры сервера: оверворлд и загруженные Rust измерения (без Rust — только оверворлд). */
    Map<String, WorldImpl> worlds() {
        Map<String, WorldImpl> w = worlds;
        if (w != null) {
            return w;
        }
        synchronized (this) {
            if (worlds == null) {
                Map<String, WorldImpl> out = new LinkedHashMap<>();
                out.put(WorldImpl.OVERWORLD, overworld);
                if (Bridge.table != null) {
                    for (String key : Bridge.world("worlds").split("\n")) {
                        if (!key.isBlank() && !out.containsKey(key.trim())) {
                            WorldImpl known = knownWorlds.get(key.trim());
                            out.put(key.trim(), known != null && !known.isUnloaded()
                                    ? known : new WorldImpl(this, key.trim()));
                        }
                    }
                }
                worlds = java.util.Collections.unmodifiableMap(out);
                knownWorlds = worlds;
            }
            return worlds;
        }
    }

    /** Игрок онлайн по UUID; {@code null} — вышел. */
    PlayerImpl onlineImpl(UUID id) {
        return online.get(id);
    }

    /** Мир по ключу измерения; неизвестный — оверворлд. */
    WorldImpl world(String key) {
        WorldImpl w = key == null ? null : worlds().get(key);
        return w != null ? w : overworld;
    }

    /**
     * { MetadataStore} сервера, как у { CraftServer}: игроки по имени
     * (как { PlayerMetadataStore}), сущности и миры по UUID, блоки по месту.
     * Выключение плагина снимает его значения ({ invalidateAll}).
     */
    static final class Metadata {
        final org.bukkit.metadata.MetadataStoreBase<org.bukkit.OfflinePlayer> players =
                new org.bukkit.metadata.MetadataStoreBase<>() {
                    @Override
                    protected String disambiguate(org.bukkit.OfflinePlayer p, String key) {
                        return p.getName().toLowerCase(java.util.Locale.ROOT) + ":" + key;
                    }
                };
        final org.bukkit.metadata.MetadataStoreBase<org.bukkit.entity.Entity> entities =
                new org.bukkit.metadata.MetadataStoreBase<>() {
                    @Override
                    protected String disambiguate(org.bukkit.entity.Entity e, String key) {
                        return e.getUniqueId() + ":" + key;
                    }
                };
        final org.bukkit.metadata.MetadataStoreBase<World> worlds =
                new org.bukkit.metadata.MetadataStoreBase<>() {
                    @Override
                    protected String disambiguate(World w, String key) {
                        return w.getUID() + ":" + key;
                    }
                };
        final org.bukkit.metadata.MetadataStoreBase<org.bukkit.block.Block> blocks =
                new org.bukkit.metadata.MetadataStoreBase<>() {
                    @Override
                    protected String disambiguate(org.bukkit.block.Block b, String key) {
                        return b.getWorld().getUID() + ":" + b.getX() + ":" + b.getY() + ":" + b.getZ() + ":" + key;
                    }
                };

        void removeAll(org.bukkit.plugin.Plugin plugin) {
            players.removeAll(plugin);
            entities.removeAll(plugin);
            worlds.removeAll(plugin);
            blocks.removeAll(plugin);
        }
    }

    Scheduler scheduler() {
        return scheduler;
    }

    /** Планировщики Folia: регион один — главный тик плагинов. */
    FoliaSchedulers folia() {
        return folia;
    }

    /** Каналы плагинов: регистрация как в Bukkit, доставка — через Rust. */
    private final org.bukkit.plugin.messaging.StandardMessenger messenger =
            new org.bukkit.plugin.messaging.StandardMessenger();
    private final org.bukkit.plugin.SimpleServicesManager services = new org.bukkit.plugin.SimpleServicesManager();
    private final org.bukkit.UnsafeValues unsafe = Stub.of(org.bukkit.UnsafeValues.class, new Unsafe());
    /** {@code Server.isStopping}: с начала выключения плагинов. */
    private volatile boolean stopping;

    void disablePlugins() {
        stopping = true;
        plugins.disablePlugins();
        net.minecraft.server.MinecraftServer.getServer().savePluginData().join();
        via.stop(logger);
    }

    public org.bukkit.plugin.messaging.Messenger getMessenger() { return messenger; }
    public org.bukkit.plugin.ServicesManager getServicesManager() { return services; }
    public boolean isStopping() { return stopping; }
    public org.bukkit.UnsafeValues getUnsafe() { return unsafe; }

    /** {@code Server.sendPluginMessage}: всем игрокам, кто слушает канал. */
    public void sendPluginMessage(org.bukkit.plugin.Plugin source, String channel, byte[] message) {
        org.bukkit.plugin.messaging.StandardMessenger.validatePluginMessage(messenger, source, channel, message);
        for (PlayerImpl p : List.copyOf(online.values())) {
            p.sendPluginMessage(source, channel, message);
        }
    }

    public java.util.Set<String> getListeningPluginChannels() {
        java.util.Set<String> out = new java.util.HashSet<>();
        for (PlayerImpl p : List.copyOf(online.values())) {
            out.addAll(p.getListeningPluginChannels());
        }
        return out;
    }

    /** Плагин выключен: снять его каналы и сервисы, как {@code SimplePluginManager}. */
    void pluginDisabled(org.bukkit.plugin.Plugin plugin) {
        messenger.unregisterIncomingPluginChannel(plugin);
        messenger.unregisterOutgoingPluginChannel(plugin);
        services.unregisterAll(plugin);
    }

    /** Главный класс плагина: загрузчик Paper, bootstrap, конструктор; `onLoad` — за вызывающим. */
    private JavaPlugin create(PluginLoader loader, PluginDescriptionFile desc) throws Throwable {
        // `paper-plugin.yml`: `loader:` runs before the main class,
        // `bootstrapper:` prepares state for onLoad.
        loader.runPaperLoader(logger);
        // Paper-семантика: во время bootstrap `Bukkit.getServer()`
        // ещё null (сервер создаётся позже). Плагины вроде CommandAPI
        // именно так различают bootstrap- и onLoad-регистрацию.
        java.lang.reflect.Field bukkitServer =
                org.bukkit.Bukkit.class.getDeclaredField("server");
        bukkitServer.setAccessible(true);
        Object savedServer = bukkitServer.get(null);
        try {
            bukkitServer.set(null, null);
            loader.runBootstrapper();
        } finally {
            bukkitServer.set(null, savedServer);
        }
        JavaPlugin plugin;
        try {
            plugin = loader.create();
        } catch (Throwable t) {
            classGroup.remove(loader);
            throw t;
        }
        plugins.plugins.put(desc.getName(), plugin);
        return plugin;
    }

    /** Команды и права из {@code plugin.yml} — до {@code onEnable} ({@code CraftServer.enablePlugin}). */
    private void declare(JavaPlugin plugin) {
        commands.registerAll(plugin.getName().toLowerCase(java.util.Locale.ROOT),
                PluginCommandYamlParser.parse(plugin));
        // Права из plugin.yml — до onEnable (`CraftServer.enablePlugin`).
        for (org.bukkit.permissions.Permission perm : plugin.getDescription().getPermissions()) {
            try {
                plugins.addPermission(perm);
            } catch (IllegalArgumentException e) {
                logger.log(Level.WARNING, "Plugin " + plugin.getName() + " tried to register permission '"
                        + perm.getName() + "' but it's already registered", e);
            }
        }
    }

    /** {@code PluginManager.loadPlugin}: плагин на ходу; включает его вызывающий. */
    JavaPlugin loadPlugin(File jar) throws org.bukkit.plugin.InvalidPluginException,
            org.bukkit.plugin.InvalidDescriptionException {
        if (!jar.isFile()) {
            throw new org.bukkit.plugin.InvalidPluginException(new java.io.FileNotFoundException(jar + " does not exist"));
        }
        PluginDescriptionFile desc;
        List<String> missing;
        try {
            desc = PluginLoader.describe(jar);
            missing = PluginOrder.missing(desc, PluginLoader.paperDeps(jar),
                    new java.util.HashSet<>(plugins.plugins.keySet()));
        } catch (java.io.IOException e) {
            throw new org.bukkit.plugin.InvalidDescriptionException(e);
        }
        if (plugins.plugins.containsKey(desc.getName())) {
            throw new org.bukkit.plugin.InvalidPluginException("Plugin " + desc.getName() + " is already loaded");
        }
        if (!missing.isEmpty()) {
            throw new org.bukkit.plugin.UnknownDependencyException(missing, jar.getName());
        }
        PluginLoader loader = null;
        try {
            loader = new PluginLoader(this, jar, desc, via.parent(getClass().getClassLoader()), classGroup);
            classGroup.add(loader);
            loader.addDeclaredLibraries(logger);
            JavaPlugin plugin = create(loader, desc);
            plugin.onLoad();
            declare(plugin);
            publishCommands();
            return plugin;
        } catch (Throwable t) {
            if (loader != null) {
                classGroup.remove(loader);
            }
            plugins.plugins.remove(desc.getName());
            throw new org.bukkit.plugin.InvalidPluginException(t);
        }
    }

    /** {@code UnsafeValues}: только версии, их спрашивают ViaVersion и ProtocolLib. */
    @SuppressWarnings("deprecation")
    public static final class Unsafe {
        public org.bukkit.inventory.ItemStack deserializeItemHover(
                net.kyori.adventure.text.event.HoverEvent.ShowItem show) {
            var material = org.bukkit.Material.matchMaterial(show.item().asString());
            if (material == null) {
                throw new IllegalArgumentException("Unknown item " + show.item());
            }
            return new org.bukkit.inventory.ItemStack(material, show.count());
        }

        public int nextEntityId() { return Integer.parseInt(Bridge.world("srv nextid")); }
        public int nextEntityId(World world) { return nextEntityId(); }
        public boolean isSupportedApiVersion(String version) {
            // `ApiVersion`: от 1.13 до версии сервера.
            if (version == null || !version.matches("\\d+(\\.\\d+){1,2}")) {
                return false;
            }
            int[] want = java.util.Arrays.stream(version.split("\\.")).mapToInt(Integer::parseInt).toArray();
            return java.util.Arrays.compare(want, new int[] {1, 13}) >= 0
                    && java.util.Arrays.compare(want, new int[] {26, 4, Integer.MAX_VALUE}) <= 0;
        }

        static final int PROTOCOL = 779;
        /**
         * Paper {@code UnsafeValues.get(RegistryKey, NamespacedKey)}:
         * Attribute.valueOf и статические поля Attribute идут сюда.
         */
        @SuppressWarnings("unchecked")
        public <T extends org.bukkit.Keyed> T get(
                io.papermc.paper.registry.RegistryKey<T> registryKey,
                org.bukkit.NamespacedKey key) {
            if (registryKey == io.papermc.paper.registry.RegistryKey.ATTRIBUTE) {
                return (T) Attributes.byKey(key);
            }
            if (registryKey == io.papermc.paper.registry.RegistryKey.ENCHANTMENT) {
                return (T) Registries.enchantment(key);
            }
            // Остальное (PotionEffect из YAML идёт сюда за MOB_EFFECT) — из реестров API.
            return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(registryKey).get(key);
        }

        /** {@code PotionType.getPotionEffects} и остальное о типе зелья идёт сюда. */
        public org.bukkit.potion.PotionType.InternalPotionData getInternalPotionData(org.bukkit.NamespacedKey key) {
            return new PotionData(key);
        }

        /** Материал с числом данных до 1.13 ({@code CraftLegacy.fromLegacyData}). */
        public org.bukkit.block.data.BlockData fromLegacy(org.bukkit.Material type, byte data) {
            return fromLegacy(new org.bukkit.material.MaterialData(type, data), true).createBlockData();
        }

        /** Версию проверяет загрузчик ({@code PluginLoaders}), код переписывает {@link LegacyCode}. */
        public void checkSupported(org.bukkit.plugin.PluginDescriptionFile description) { }
        public byte[] processClass(org.bukkit.plugin.PluginDescriptionFile description, String path, byte[] code) {
            return code;
        }

        public int getProtocolVersion() { return PROTOCOL; }
        static final int DATA_VERSION = 5141;
        public int getDataVersion() { return DATA_VERSION; }

        /** {@code UnsafeValues#getMainLevelName}: имя основного мира. */
        public String getMainLevelName() { return "world"; }

        /** `Material.asBlockType()` для legacy-констант: без этого `isBlock()` падал. */
        public org.bukkit.Material fromLegacy(org.bukkit.Material type) {
            if (type == null || !type.isLegacy()) {
                return type;
            }
            return LegacyMaterials.modernize(type, type.getId() < 256);
        }

        public org.bukkit.Material fromLegacy(org.bukkit.material.MaterialData data) {
            return fromLegacy(data, false);
        }

        public org.bukkit.Material fromLegacy(org.bukkit.material.MaterialData data,
                boolean legacyName) {
            if (data == null || data.getItemType() == null) {
                return null;
            }
            org.bukkit.Material type = data.getItemType();
            if (!type.isLegacy()) {
                return type;
            }
            if (legacyName) {
                return type;
            }
            return LegacyMaterials.modernize(data, type.getId() < 256);
        }

        public org.bukkit.Material toLegacy(org.bukkit.Material type) {
            return type;
        }

        public org.bukkit.Material getMaterial(String name, int data) {
            return org.bukkit.Material.matchMaterial(name);
        }

        /** {@code ItemStack#modifyItemStack}: компоненты {@code [..]} поверх стопки. */
        public org.bukkit.inventory.ItemStack modifyItemStack(org.bukkit.inventory.ItemStack stack, String arguments) {
            org.bukkit.inventory.ItemStack parsed = ItemFactoryImpl.API.createItemStack(
                    stack.getType().getKey() + arguments.trim());
            StackImpl.Data data = StackImpl.data(stack).copy();
            net.minecraft.nbt.CompoundTag components = ItemWire.write(data);
            net.minecraft.nbt.CompoundTag added = ItemWire.write(StackImpl.data(parsed));
            added.keySet().forEach(k -> components.put(k, added.get(k)));
            StackImpl.Data merged = new StackImpl.Data();
            ItemWire.read(components, merged);
            stack.setItemMeta(ItemKinds.create(stack.getType(), merged));
            return stack;
        }

        /** {@code ItemStack.deserialize} нового формата (YAML плагинов). */
        public org.bukkit.inventory.ItemStack deserializeStack(java.util.Map<String, Object> map) {
            return StackImpl.deserializeStack(map);
        }

        /** {@code ItemStack.CODEC} в JSON с {@code DataVersion}. */
        public com.google.gson.JsonObject serializeItemAsJson(org.bukkit.inventory.ItemStack item) {
            net.minecraft.nbt.CompoundTag tag = ItemWire.stackTag(item);
            if (tag == null) {
                throw new IllegalArgumentException("Cannot serialize empty item");
            }
            com.google.gson.JsonObject json = ItemWire.json(tag).getAsJsonObject();
            json.addProperty("DataVersion", DATA_VERSION);
            return json;
        }

        public org.bukkit.inventory.ItemStack deserializeItemFromJson(com.google.gson.JsonObject json) {
            if (json == null || !json.has("id")) {
                throw new IllegalArgumentException("Not an item: " + json);
            }
            com.google.gson.JsonObject copy = json.deepCopy();
            copy.remove("DataVersion");
            return ItemWire.stack((net.minecraft.nbt.CompoundTag) ItemNbtCodec.jsonToTag(copy));
        }

        /**
         * Paper API: {@code ItemStack(Material, int)} создаёт craftDelegate
         * через {@code ItemType.createItemStack -> Unsafe.createItemStack}.
         * Без этого у обычного {@code new ItemStack(...)} craftDelegate
         * остаётся null, и {@code ItemStack.getData(...)} падает (nightcore,
         * ExcellentCrates).
         */
        public org.bukkit.inventory.ItemStack createItemStack(
                org.bukkit.inventory.ItemType type, int amount) {
            org.bukkit.Material material = type == null ? null : type.asMaterial();
            return new StackImpl(material == null ? org.bukkit.Material.AIR : material,
                    Math.max(amount, 1));
        }

        public org.bukkit.inventory.ItemStack createItemStack(
                org.bukkit.inventory.ItemType type) {
            return createItemStack(type, 1);
        }
    }

    /** Общая часть до создания плагинов: порядок, загрузчики, библиотеки. */
    private Loaders prepare(File dir) {
        pluginsDir = dir;
        LegacyEnums.install();
        if (Bukkit.getServer() == null) {
            Bukkit.setServer(api);
        }
        try {
            net.minecraft.core.registries.BuiltInRegistries.populateVanillaItems();
        } catch (Throwable t) {
            logger.log(Level.WARNING, "populateVanillaItems failed: " + t);
        }
        silenceTimings();
        dir.mkdirs();
        File[] jars = dir.listFiles((d, n) -> n.endsWith(".jar"));
        if (jars == null) {
            return null;
        }
        java.util.Arrays.sort(jars);
        // Via — библиотекой, до остальных: её загрузчик станет им родителем.
        jars = via.claim(jars, logger).toArray(File[]::new);
        via.start(dir, this, logger);
        if (via.host != null) {
            commands.register("viaversion", via.command());
        }
        // Загрузка плагинов останавливает сервер на всё время `onEnable`: тик
        // ещё не пошёл, игроки ждут. Без сообщений это выглядело как зависание,
        // поэтому каждая фаза объявляется заранее — видно, на чём именно стоит.
        logger.info("plugins: " + jars.length + " jar(s) in " + dir + ", loading...");
        List<PluginOrder.Candidate> candidates = new ArrayList<>();
        for (File jar : jars) {
            try {
                candidates.add(new PluginOrder.Candidate(jar, PluginLoader.describe(jar),
                        PluginLoader.paperDeps(jar)));
            } catch (Throwable t) {
                logger.log(Level.SEVERE, "Could not load " + jar.getName() + ": " + t.getMessage());
            }
        }
        // Как Paper: зависимости — раньше зависящих, `loadbefore` — наоборот.
        List<PluginOrder.Candidate> order = PluginOrder.sort(candidates, plugins.plugins.keySet(), logger);
        // Как на Paper: реестры ванили подняты до первого класса плагина.
        VanillaBootstrap.await();
        // Двухфазная загрузка, как в Paper/CraftBukkit: сначала создать и
        // зарегистрировать загрузчик каждого плагина в общей группе, затем
        // разрешить зависимости и создать главные классы в порядке зависимостей.
        // Без первой фазы плагин не видит классы плагина, который идёт позже
        // (CustomDiscs реализует интерфейс PacketEvents, а PacketEvents
        // загружается после него по алфавиту).
        List<PluginLoader> loaders = new ArrayList<>(order.size());
        int skipped = 0;
        List<PluginDescriptionFile> descriptions = new ArrayList<>(order.size());
        List<File> loaderJars = new ArrayList<>(order.size());
        for (int i = 0; i < order.size(); i++) {
            File jar = order.get(i).jar();
            PluginDescriptionFile desc = order.get(i).description();
            String label = jar.getName();
            logger.info("plugins: [" + (i + 1) + "/" + order.size() + "] " + label);
            try {
                if (plugins.plugins.containsKey(desc.getName())) {
                    logger.warning("Duplicate plugin " + desc.getName() + " in " + jar.getName());
                    continue;
                }
                PluginLoader loader = new PluginLoader(this, jar, desc,
                        via.parent(getClass().getClassLoader()), classGroup);
                classGroup.add(loader);
                loaders.add(loader);
                descriptions.add(desc);
                loaderJars.add(jar);
                int before = loader.declaredLibraryCount();
                if (before > 0) {
                    logger.info("plugins: " + desc.getName() + " declares " + before
                            + " library(ies), resolving...");
                }
                loader.addDeclaredLibraries(logger);
            } catch (Throwable t) {
                if (!Internals.report(logger, jar.getName(), "loading", t)) {
                    logger.log(Level.SEVERE, "Could not load " + jar.getName(), t);
                    logCauseChain(jar.getName(), t);
                } else {
                    skipped++;
                }
            }
        }
        return new Loaders(loaders, descriptions, loaderJars, order.size(), skipped);
    }

    /** Загружает jar из каталога и включает плагины. Возвращает число включённых. */
    int loadAndEnable(File dir) {
        long started = System.nanoTime();
        Loaders ready = prepared != null ? prepared : prepare(dir);
        prepared = null;
        registerBuiltins();
        if (ready == null) {
            return 0;
        }
        SpawnRules.load(new File(dir.getAbsoluteFile().getParentFile(), "bukkit.yml"));
        List<PluginLoader> loaders = ready.loaders();
        List<PluginDescriptionFile> descriptions = ready.descriptions();
        List<File> loaderJars = ready.jars();
        int skipped = ready.skipped();
        List<JavaPlugin> loaded = new ArrayList<>(ready.count());
        java.util.Set<String> loadedNames = new java.util.HashSet<>(plugins.plugins.keySet());
        for (int k = 0; k < loaders.size(); k++) {
            PluginLoader loader = loaders.get(k);
            PluginDescriptionFile desc = descriptions.get(k);
            File jar = loaderJars.get(k);
            try {
                long one = System.nanoTime();
                List<String> missing = PluginOrder.missing(desc,
                        PluginLoader.paperDeps(jar), loadedNames);
                if (!missing.isEmpty()) {
                    logger.severe("Could not load '" + jar.getName()
                            + "': dependencies failed to load: " + missing);
                    classGroup.remove(loader);
                    continue;
                }
                JavaPlugin plugin = create(loader, desc);
                loadedNames.add(desc.getName());
                loadedNames.addAll(desc.getProvides());
                plugin.onLoad();
                loaded.add(plugin);
                logger.info("plugins: " + desc.getName() + " loaded in " + ms(one) + " ms");
            } catch (Throwable t) {
                if (!Internals.report(logger, jar.getName(), "loading", t)) {
                    logger.log(Level.SEVERE, "Could not load " + jar.getName(), t);
                    logCauseChain(jar.getName(), t);
                } else {
                    skipped++;
                }
            }
        }
        int enabled = 0;
        for (JavaPlugin plugin : loaded) {
            long one = System.nanoTime();
            logger.info("plugins: enabling " + plugin.getName() + "...");
            declare(plugin);
            // ProtocolLib: привязать CHAT_COMMAND к нашему NMS-классу до onEnable.
            ProtocolBridge.prepare(plugin);
            // WorldEdit без NMS-адаптера: подписаться на ConfigurationLoadEvent,
            // чтобы поставить API-адаптер до первого PlatformReadyEvent.
            WorldEditSupport.prepare(plugin);
            plugins.enablePlugin(plugin);
            // Запасной путь, если слушатель не сработал (другая версия WorldEdit).
            WorldEditSupport.install(plugin);
            if (plugin.isEnabled()) {
                enabled++;
            }
            // `onEnable` бывает долгим (BlueMap грузит ресурсы): время видно,
            // и по нему понятно, кого ждать при следующем запуске.
            logger.info("plugins: " + plugin.getName()
                    + (plugin.isEnabled() ? " enabled" : " failed") + " in " + ms(one) + " ms");
        }
        // `CraftServer.enablePlugins(POSTWORLD)`: `/help` — запасной, после плагинов.
        // Paper: LifecycleEvents.COMMANDS выполняются после onEnable всех
        // плагинов (Incendo Cloud ожидает именно этот порядок).
        // Плагины уже включены: сбой одного из шагов не повод выключать их всех.
        guarded("tag lifecycle", this::flushLifecycleTags);
        guarded("command lifecycle", this::flushLifecycleCommands);
        guarded("fallback commands", commands::setFallbackCommands);
        guarded("help topics", () -> help.rebuild(commands.getCommands()));
        publishCommands();
        // Без своих плагинов (только ViaVersion) слушателей никто не добавлял,
        // а часть запросов ядра идёт без них: команды RCON, список плагинов.
        plugins.updateListenerMask();
        logger.info("plugins: " + enabled + " of " + loaded.size() + " enabled"
                + (skipped > 0 ? ", " + skipped + " skipped (missing server internals)" : "")
                + " in " + ms(started) + " ms");
        // `MinecraftServer.runServer`: один раз за запуск, после включения плагинов.
        if (loadType == org.bukkit.event.server.ServerLoadEvent.LoadType.STARTUP) {
            plugins.callEvent(new io.papermc.paper.threadedregions.RegionizedServerInitEvent());
        }
        plugins.callEvent(new org.bukkit.event.server.ServerLoadEvent(loadType));
        return enabled;
    }

    private void guarded(String step, Runnable action) {
        try {
            action.run();
        } catch (Throwable t) {
            logger.log(Level.SEVERE, "plugins: " + step + " failed", t);
        }
    }

    /** Тип для {@code ServerLoadEvent}: запуск или `/reload`. */
    private org.bukkit.event.server.ServerLoadEvent.LoadType loadType =
            org.bukkit.event.server.ServerLoadEvent.LoadType.STARTUP;

    /**
     * Права {@code bukkit.command.*} и команды, которые Paper регистрирует сам
     * ({@code PaperCommands}): {@code /plugins}, {@code /version}, {@code /mspt}.
     * {@code /reload} и {@code /timings} добавляет конструктор {@code SimpleCommandMap}.
     */
    private void registerBuiltins() {
        if (!corePermissions) {
            corePermissions = true;
            Registries.bootstrap();
            org.bukkit.util.permissions.DefaultPermissions.registerCorePermissions();
            // Paper: `/mspt` только для операторов.
            if (plugins.getPermission("bukkit.command.mspt") == null) {
                plugins.addPermission(new org.bukkit.permissions.Permission("bukkit.command.mspt",
                        "Allows the user to view server tick times", org.bukkit.permissions.PermissionDefault.OP));
            }
        }
        for (Command c : PaperCommands.all(() -> Bridge.world("mspt"))) {
            commands.register("bukkit", c);
        }
        registerVanillaCommandNames();
    }

    /**
     * Paper отдаёт всё ванильное дерево команд через
     * {@code Server.getCommandMap()}. Chunkwake исполняет дерево в Rust,
     * поэтому регистрирует видимые API-заглушки для имён, которые ещё не занял
     * плагин. Диспетчеризация остаётся в командном слое Rust.
     */
    private void registerVanillaCommandNames() {
        try (var in = ChunkwakeServer.class.getResourceAsStream("/vanilla-command-names.txt")) {
            if (in == null) {
                return;
            }
            for (String line : new String(in.readAllBytes(), java.nio.charset.StandardCharsets.US_ASCII)
                    .split("\\R")) {
                String name = line.trim();
                if (name.isEmpty()
                        || commands.getCommand(name) != null
                        || commands.getCommand("minecraft:" + name) != null) {
                    continue;
                }
                commands.register("minecraft", vanillaCommand(name));
            }
        } catch (java.io.IOException ignored) {
            Bridge.log(2, "vanilla command names unavailable");
        }
        // Алиасы Paper/Bukkit, которые есть в CraftCommandMap, но отсутствуют
        // в отчёте команд Mojang.
        java.util.Map<String, org.bukkit.command.Command> known = commands.getKnownCommands();
        for (String name : java.util.List.of(
                "minecraft:version", "paper", "paper:mspt", "reload", "restart",
                "spark", "spigot", "timings", "tps")) {
            known.putIfAbsent(name, vanillaCommand(name));
        }
    }

    private static org.bukkit.command.Command vanillaCommand(String name) {
        return new VanillaCommand(name);
    }

    /**
     * Ванильная команда в {@code CommandMap}: исполняет её Rust-дерево
     * ({@code Bukkit.dispatchCommand}, {@code Player.performCommand}), поэтому
     * в {@link #publishCommands()} она не должна перекрывать встроенную.
     */
    static final class VanillaCommand extends org.bukkit.command.Command {
        VanillaCommand(String name) {
            super(name);
        }

        /** Как {@code VanillaCommandWrapper}: имя достаётся команде плагина. */
        @Override public boolean canBeOverriden() { return true; }

        @Override
        public boolean execute(org.bukkit.command.CommandSender sender, String label,
                String[] args) {
            String line = getName() + (args.length == 0 ? "" : " " + String.join(" ", args));
            String reply = run(sender, line.startsWith("minecraft:") ? line.substring(10) : line);
            if (reply.isEmpty() || reply.charAt(0) == 'U') {
                return false;
            }
            String text = reply.substring(1);
            if (reply.charAt(0) == 'T' && !text.isEmpty()) {
                sender.sendMessage(text);
            } else if (reply.charAt(0) == 'F') {
                sender.sendMessage(net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                        .deserialize(text));
            }
            return true;
        }

        /** Как {@code VanillaCommandWrapper.getListener}: чьими правами и откуда. */
        private static String run(org.bukkit.command.CommandSender sender, String line) {
            if (sender instanceof org.bukkit.command.ProxiedCommandSender proxied) {
                return run(proxied.getCallee(), line);
            }
            if (sender instanceof org.bukkit.entity.Player player) {
                return Bridge.world("command " + player.getUniqueId() + " - " + line);
            }
            org.bukkit.Location at = sender instanceof org.bukkit.entity.Entity entity ? entity.getLocation()
                    : sender instanceof org.bukkit.command.BlockCommandSender block
                            ? block.getBlock().getLocation().add(0.5, 0.5, 0.5) : null;
            if (at == null) {
                boolean console = sender instanceof org.bukkit.command.ConsoleCommandSender;
                return Bridge.world("command " + (console ? "!" : "-") + " - " + line);
            }
            return WorldImpl.request(at.getWorld(), "command - " + at.getX() + "," + at.getY() + "," + at.getZ()
                    + "," + at.getYaw() + "," + at.getPitch() + " " + line);
        }

        @Override
        public java.util.List<String> tabComplete(org.bukkit.command.CommandSender sender,
                String alias, String[] args) {
            return java.util.List.of();
        }
    }

    /**
     * {@code Bukkit.reload}: выключить плагины, закрыть их загрузчики и загрузить
     * каталог заново. Via остаётся: она поднята библиотекой, а не плагином.
     */
    public void reload() {
        if (Lifecycle.registered) {
            throw new IllegalStateException(
                    "A lifecycle event handler has been registered which makes reloading plugins not possible");
        }
        List<org.bukkit.plugin.Plugin> own = new ArrayList<>();
        for (org.bukkit.plugin.Plugin p : plugins.plugins.values()) {
            if (p instanceof JavaPlugin) {
                own.add(p);
            }
        }
        java.util.Collections.reverse(own);
        for (org.bukkit.plugin.Plugin p : own) {
            plugins.disablePlugin(p);
        }
        for (org.bukkit.plugin.Plugin p : own) {
            plugins.plugins.remove(p.getName());
            if (p.getClass().getClassLoader() instanceof PluginLoader loader) {
                classGroup.remove(loader);
                try {
                    loader.close();
                } catch (java.io.IOException e) {
                    logger.log(Level.WARNING, "Could not close the class loader of " + p.getName(), e);
                }
            }
        }
        plugins.clearPermissions();
        corePermissions = false;
        commands.clearCommands();
        help.clear();
        loadType = org.bukkit.event.server.ServerLoadEvent.LoadType.RELOAD;
        loadAndEnable(pluginsDir);
    }

    /** `/reload permissions`: файла `permissions.yml` у нас нет — перечитывать нечего. */
    public void reloadPermissions() {}

    /** `/reload commands`: алиасов из `commands.yml` у нас нет. */
    public boolean reloadCommandAliases() { return true; }

    /** Датапаки при `/reload` не перезагружаются. */
    public void reloadData() {
        logger.info("Data packs are not reloaded by Chunkwake; restart the server to apply changes");
    }

    private static long ms(long from) {
        return (System.nanoTime() - from) / 1_000_000;
    }

    /** paper-api при первом вызове команды шлёт предупреждение «timings в no-op режиме». */
    private void silenceTimings() {
        try {
            var f = co.aikar.timings.Timings.class.getDeclaredField("warnedAboutDeprecationOnEnable");
            f.setAccessible(true);
            f.setBoolean(null, true);
        } catch (ReflectiveOperationException | RuntimeException e) {
            logger.fine("timings: " + e);
        }
    }

    /**
     * Метки команд для дерева `commands` у клиента: строки `метка\tdefault`
     * через '\n'. Метки — все ключи {@code CommandMap}, с `bukkit:pl` и т. п., как
     * у Paper; `default` — кому команда видна (см. {@link #access}).
     */
    private void publishCommands() {
        StringBuilder sb = new StringBuilder();
        for (var e : commands.getKnownCommands().entrySet()) {
            // Заглушки ванильных команд видны Bukkit API, но исполняет их
            // Rust-дерево; перекрывать ими встроенные команды нельзя.
            if (e.getValue() instanceof VanillaCommand) {
                continue;
            }
            if (!sb.isEmpty()) sb.append('\n');
            sb.append(e.getKey()).append('\t').append(access(e.getValue()));
        }
        Bridge.setCommands(sb.toString());
    }

    /**
     * Кому видна команда без выдачи прав плагином: по default её прав, как
     * {@code testPermissionSilent} у {@code PermissibleBase}. Незарегистрированное
     * право — {@code Permission.DEFAULT_PERMISSION} (операторы). Права через `;` —
     * хватает любого.
     */
    String access(Command c) {
        String perm = c.getPermission();
        if (perm == null || perm.isEmpty()) {
            return "true";
        }
        boolean ops = false;
        boolean notOps = false;
        for (String name : perm.split(";")) {
            org.bukkit.permissions.Permission p = plugins.getPermission(name);
            switch (p == null ? org.bukkit.permissions.Permission.DEFAULT_PERMISSION : p.getDefault()) {
                case TRUE -> {
                    return "true";
                }
                case OP -> ops = true;
                case NOT_OP -> notOps = true;
                case FALSE -> {}
            }
        }
        return ops && notOps ? "true" : ops ? "op" : notOps ? "notop" : "false";
    }

    // --- вызовы из Rust ---

    /** Игроки между {@code PlayerLoginEvent} и входом: тот же объект уходит в {@code join}. */
    final Map<UUID, PlayerImpl> logins = new java.util.concurrent.ConcurrentHashMap<>();

    /** Имена входов: нужны `getOfflinePlayer`/`OfflinePlayer.getName`. */
    private final Map<UUID, String> knownNames = new java.util.concurrent.ConcurrentHashMap<>();
    private final Map<UUID, Long> seen = new java.util.concurrent.ConcurrentHashMap<>();
    /** Заполненный кэш профилей (`completeFromCache`/`update`), как в Paper. */
    private final Map<UUID, ProfileImpl> profileById = new java.util.concurrent.ConcurrentHashMap<>();
    private final Map<String, ProfileImpl> profileByName = new java.util.concurrent.ConcurrentHashMap<>();

    /** Запомнить профиль с именем и UUID для `completeFromCache`. */
    void rememberProfile(ProfileImpl profile) {
        if (profile == null || profile.getId() == null || profile.getName() == null
                || profile.getName().isBlank()) {
            return;
        }
        ProfileImpl copy = profile.clone();
        profileById.put(copy.getId(), copy);
        profileByName.put(copy.getName().toLowerCase(java.util.Locale.ROOT), copy);
    }

    ProfileImpl cachedProfileById(UUID id) {
        if (id == null) {
            return null;
        }
        PlayerImpl onlinePlayer = online.get(id);
        if (onlinePlayer != null) {
            com.destroystokyo.paper.profile.PlayerProfile p = onlinePlayer.getPlayerProfile();
            if (p instanceof ProfileImpl impl) {
                return impl;
            }
        }
        ProfileImpl cached = profileById.get(id);
        if (cached != null) {
            return cached.clone();
        }
        String name = knownNames.get(id);
        return name == null ? null : new ProfileImpl(id, name);
    }

    ProfileImpl cachedProfileByName(String name) {
        if (name == null || name.isBlank()) {
            return null;
        }
        Player onlinePlayer = getPlayerExact(name);
        if (onlinePlayer != null) {
            com.destroystokyo.paper.profile.PlayerProfile p = onlinePlayer.getPlayerProfile();
            if (p instanceof ProfileImpl impl) {
                return impl;
            }
        }
        ProfileImpl cached = profileByName.get(name.toLowerCase(java.util.Locale.ROOT));
        if (cached != null) {
            return cached.clone();
        }
        for (Map.Entry<UUID, String> e : knownNames.entrySet()) {
            if (e.getValue().equalsIgnoreCase(name)) {
                return new ProfileImpl(e.getKey(), e.getValue());
            }
        }
        return null;
    }

    void join(UUID id, String name) {
        PlayerImpl pending = logins.remove(id);
        PlayerImpl p = pending != null ? pending : new PlayerImpl(this, id, name);
        p.online = true;
        knownNames.put(id, name);
        seen.put(id, System.currentTimeMillis());
        online.put(id, p);
        rememberProfile(p.profile);
        Component msg = Component.translatable("multiplayer.player.joined", NamedTextColor.YELLOW,
                Component.text(name));
        PlayerJoinEvent e = new PlayerJoinEvent(p.api, msg);
        plugins.callEvent(e);
        if (p.api instanceof org.bukkit.craftbukkit.entity.CraftPlayer craft) {
            craft.getHandle().connection.connection.restoreChannel();
        }
        if (e.joinMessage() != null) {
            announce(e.joinMessage());
        }
        // `CraftPlayer.sendSupportedChannels`: клиент узнаёт входящие каналы плагинов.
        p.sendSupportedChannels(messenger.getIncomingChannels());
    }

    /** Сущности с {@code setVisibleByDefault(false)}. */
    final java.util.Set<Integer> hiddenByDefault = java.util.concurrent.ConcurrentHashMap.newKeySet();

    /** Набор нужных событий изменился не из-за слушателей (разговор с игроком). */
    void listenersChanged() { plugins.updateListenerMask(); }

    void quit(UUID id) {
        logins.remove(id);
        PlayerImpl p = online.get(id);
        if (p == null) {
            return;
        }
        p.closeLocal(org.bukkit.event.inventory.InventoryCloseEvent.Reason.DISCONNECT);
        Component msg = Component.translatable("multiplayer.player.left", NamedTextColor.YELLOW,
                Component.text(p.name));
        // После `PlayerKickEvent` — его сообщение о выходе и причина KICKED, как у Paper.
        if (p.kicked) {
            msg = p.kickLeaveMessage;
        }
        MapViewImpl.forget(p.id);
        PlayerQuitEvent e = new PlayerQuitEvent(p.api, msg,
                p.kicked ? PlayerQuitEvent.QuitReason.KICKED : PlayerQuitEvent.QuitReason.DISCONNECTED);
        plugins.callEvent(e);
        p.conversations.abandonAll();
        BossBars.quit(id);
        EntityExtras.ALLIES.remove(id);
        LivingExtras.EXEMPT.remove(id);
        online.remove(id);
        online.values().forEach(other -> other.forget(p));
        knownNames.put(id, p.name);
        seen.put(id, System.currentTimeMillis());
        p.online = false;
        if (e.quitMessage() != null) {
            announce(e.quitMessage());
        }
        PlayerEventTable.connectionClosed(this, p);
    }

    /** true — событие отменено, блок надо вернуть. */
    /**
     * {@code BlockBreakEvent} в мире самого игрока; {@code exp} — опыт по
     * умолчанию. Ответ: 1 — отмена, иначе опыт со сдвигом на 2 бита и бит 2,
     * если {@code setDropItems(false)}.
     */
    int blockBreak(UUID id, int x, int y, int z, String exp) {
        PlayerImpl p = online.get(id);
        int before = Integer.parseInt(exp);
        if (p == null) {
            return before << 2;
        }
        WorldImpl outer = eventWorld.get();
        eventWorld.set(WorldImpl.of(p.getWorld()));
        try {
            BlockBreakEvent e = new BlockBreakEvent(p.getWorld().getBlockAt(x, y, z), p.api);
            e.setExpToDrop(before);
            plugins.callEvent(e);
            return e.isCancelled() ? 1 : Math.clamp(e.getExpToDrop(), 0, 1 << 28) << 2 | (e.isDropItems() ? 0 : 2);
        } finally {
            if (outer == null) {
                eventWorld.remove();
            } else {
                eventWorld.set(outer);
            }
        }
    }

    /** `Server.createChunkData(World)` для `ChunkGenerator.createChunkData`. */
    public org.bukkit.generator.ChunkGenerator.ChunkData createChunkData(World world) {
        return ChunkGeneratorHost.createChunkData(world);
    }

    /** Событие с ответом из Rust (формат — {@link Events}). */
    /** Мир события, которое сейчас разбирает поток ({@code MobImpl.of} по id). */
    private final ThreadLocal<WorldImpl> eventWorld = new ThreadLocal<>();

    /** Мир текущего события; вне события — оверворлд. */
    WorldImpl eventWorld() {
        WorldImpl w = eventWorld.get();
        return w != null ? w : overworld;
    }

    /** Событие из Rust: метка измерения {@code \1ключ\1} снимается здесь. */
    String event(int kind, UUID id, String arg) {
        WorldImpl in = overworld;
        if (!arg.isEmpty() && arg.charAt(0) == 1) {
            int end = arg.indexOf(1, 1);
            in = world(arg.substring(1, end));
            arg = arg.substring(end + 1);
        }
        WorldImpl outer = eventWorld.get();
        eventWorld.set(in);
        try {
            EventTable.Entry entry = EventTable.get(kind);
            if (kind == Bridge.EVENT_INVENTORY_CLICK || kind == Bridge.EVENT_INVENTORY_CLOSE
                    || kind == Bridge.EVENT_INVENTORY_OPEN) {
                ViewImpl.IN_EVENT.set(true);
            }
            return entry != null ? entry.fire(this, id, in, arg) : event(kind, id, arg, in.api);
        } finally {
            if (kind == Bridge.EVENT_INVENTORY_CLICK || kind == Bridge.EVENT_INVENTORY_CLOSE
                    || kind == Bridge.EVENT_INVENTORY_OPEN) {
                ViewImpl.IN_EVENT.remove();
            }
            if (outer == null) {
                eventWorld.remove();
            } else {
                eventWorld.set(outer);
            }
        }
    }

    private String event(int kind, UUID id, String arg, World world) {
        if (kind == Bridge.EVENT_CHUNK_GENERATOR) {
            return ChunkGeneratorHost.generate(arg);
        }
        if (kind == Bridge.EVENT_CHUNK_LOAD) {
            // `<dimension> <x> <z> <isNew>`; событие вызовется на тике.
            String[] f = arg.split(" ");
            WorldImpl target = world(f.length > 0 ? f[0] : null);
            if (target == null) {
                target = overworld;
            }
            boolean isNew = f.length > 3 && !"0".equals(f[3]);
            ChunkEvents.queue(target, Integer.parseInt(f[1]), Integer.parseInt(f[2]), isNew);
            return "";
        }
        if (kind == Bridge.EVENT_REDSTONE) {
            // Без игрока, пачкой через `;`: x y z старая новая → новая сила по
            // каждому (пусто — плагин не менял).
            String[] items = arg.split(";", -1);
            StringBuilder out = new StringBuilder();
            for (int i = 0; i < items.length; i++) {
                String[] f = items[i].split(" ");
                int now = Integer.parseInt(f[4]);
                var e = new org.bukkit.event.block.BlockRedstoneEvent(
                        world.getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2])),
                        Integer.parseInt(f[3]), now);
                api.getPluginManager().callEvent(e);
                if (i > 0) {
                    out.append(';');
                }
                if (e.getNewCurrent() != now) {
                    out.append(e.getNewCurrent());
                }
            }
            return out.toString();
        }
        if (kind >= Bridge.EVENT_MOVE_ITEM && kind <= Bridge.EVENT_DISPENSE
                || kind == Bridge.EVENT_CAMPFIRE_START || kind == Bridge.EVENT_COOK) {
            return BlockEvents.fire(api.getPluginManager(), world, kind, arg);
        }
        if (kind == Bridge.EVENT_CREATURE_SPAWN || kind == Bridge.EVENT_BREED
                || kind == Bridge.EVENT_SLIME_SPLIT) {
            return MobImpl.fire(api.getPluginManager(), kind, arg);
        }
        if (kind == Bridge.EVENT_PISTON) {
            String[] f = arg.split(" ");
            var piston = world.getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]));
            var face = org.bukkit.block.BlockFace.valueOf(f[3].toUpperCase(java.util.Locale.ROOT));
            List<org.bukkit.block.Block> moved = new java.util.ArrayList<>();
            if (f.length > 5) {
                for (String b : f[5].split(";")) {
                    String[] c = b.split(",");
                    moved.add(world.getBlockAt(Integer.parseInt(c[0]), Integer.parseInt(c[1]), Integer.parseInt(c[2])));
                }
            }
            org.bukkit.event.block.BlockPistonEvent e = f[4].equals("1")
                    ? new org.bukkit.event.block.BlockPistonExtendEvent(piston, moved, face)
                    : new org.bukkit.event.block.BlockPistonRetractEvent(piston, moved, face);
            api.getPluginManager().callEvent(e);
            return e.isCancelled() ? "c" : "";
        }
        if (kind == Bridge.EVENT_WEATHER_CHANGE || kind == Bridge.EVENT_THUNDER_CHANGE) {
            // 1|0 ПРИЧИНА
            String[] f = arg.trim().split(" ");
            boolean to = f[0].equals("1");
            org.bukkit.event.Cancellable e;
            if (kind == Bridge.EVENT_WEATHER_CHANGE) {
                var cause = f.length > 1 ? org.bukkit.event.weather.WeatherChangeEvent.Cause.valueOf(f[1])
                        : org.bukkit.event.weather.WeatherChangeEvent.Cause.UNKNOWN;
                var w = new org.bukkit.event.weather.WeatherChangeEvent(world, to, cause);
                api.getPluginManager().callEvent(w);
                e = w;
            } else {
                var cause = f.length > 1 ? org.bukkit.event.weather.ThunderChangeEvent.Cause.valueOf(f[1])
                        : org.bukkit.event.weather.ThunderChangeEvent.Cause.UNKNOWN;
                var t = new org.bukkit.event.weather.ThunderChangeEvent(world, to, cause);
                api.getPluginManager().callEvent(t);
                e = t;
            }
            return e.isCancelled() ? "c" : "";
        }
        if (kind == Bridge.EVENT_IGNITE) {
            // x y z ПРИЧИНА [sx sy sz|-] [uuid|-]
            String[] f = arg.trim().split(" ");
            var block = world.getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]));
            var cause = org.bukkit.event.block.BlockIgniteEvent.IgniteCause.valueOf(f[3]);
            int i = 4;
            org.bukkit.block.Block source = null;
            if (f.length > i && !f[i].equals("-") && f.length > i + 2) {
                source = world.getBlockAt(Integer.parseInt(f[i]), Integer.parseInt(f[i + 1]), Integer.parseInt(f[i + 2]));
                i += 3;
            } else {
                i += 1;
            }
            org.bukkit.entity.Player player = null;
            if (f.length > i && !f[i].equals("-")) {
                PlayerImpl who = online.get(UUID.fromString(f[i]));
                player = who == null ? null : who.api;
            }
            var e = player != null
                    ? new org.bukkit.event.block.BlockIgniteEvent(block, cause, (org.bukkit.entity.Entity) player)
                    : source != null
                            ? new org.bukkit.event.block.BlockIgniteEvent(block, cause, source)
                            : new org.bukkit.event.block.BlockIgniteEvent(block, cause, (org.bukkit.entity.Entity) null);
            api.getPluginManager().callEvent(e);
            return e.isCancelled() ? "c" : "";
        }
        if (kind == Bridge.EVENT_ENTITY_TARGET) {
            // Строка на смену цели: `id вид ЦЕЛЬ` (`P uuid`, `M id вид`, `-`).
            String[] lines = arg.split("\n", -1);
            StringBuilder out = new StringBuilder();
            for (int i = 0; i < lines.length; i++) {
                String[] f = lines[i].trim().split(" ");
                if (i > 0) {
                    out.append('\n');
                }
                if (f.length < 3) {
                    continue;
                }
                var mob = MobImpl.of(Integer.parseInt(f[0]), f[1]);
                org.bukkit.entity.LivingEntity target = null;
                var reason = org.bukkit.event.entity.EntityTargetEvent.TargetReason.FORGOT_TARGET;
                if (f[2].equals("P") && f.length > 3) {
                    PlayerImpl who = online.get(UUID.fromString(f[3]));
                    target = who == null ? null : who.api;
                    reason = org.bukkit.event.entity.EntityTargetEvent.TargetReason.CLOSEST_PLAYER;
                } else if (f[2].equals("M") && f.length > 4) {
                    target = MobImpl.of(Integer.parseInt(f[3]), f[4]);
                    reason = org.bukkit.event.entity.EntityTargetEvent.TargetReason.CLOSEST_ENTITY;
                }
                org.bukkit.event.entity.EntityTargetEvent e = target != null
                        ? new org.bukkit.event.entity.EntityTargetLivingEntityEvent(mob, target, reason)
                        : new org.bukkit.event.entity.EntityTargetEvent(mob, null, reason);
                api.getPluginManager().callEvent(e);
                if (e.isCancelled()) {
                    out.append('c');
                }
            }
            return out.toString();
        }
        if (kind == Bridge.EVENT_VILLAGER_REPLENISH) {
            return Events.villagerReplenish(api.getPluginManager(), this, arg);
        }
        if (kind == Bridge.EVENT_PHANTOM_PRE_SPAWN) {
            return Events.phantomPreSpawn(api.getPluginManager(), this, arg);
        }
        if (kind == Bridge.EVENT_LEAVES_DECAY) {
            String[] f = arg.trim().split(" ");
            var e = new org.bukkit.event.block.LeavesDecayEvent(
                    world.getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2])));
            api.getPluginManager().callEvent(e);
            return e.isCancelled() ? "c" : "";
        }
        if (kind == Bridge.EVENT_BURN) {
            String[] f = arg.trim().split(" ");
            var block = world.getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]));
            var fire = world.getBlockAt(Integer.parseInt(f[3]), Integer.parseInt(f[4]), Integer.parseInt(f[5]));
            var e = new org.bukkit.event.block.BlockBurnEvent(block, fire);
            api.getPluginManager().callEvent(e);
            return e.isCancelled() ? "c" : "";
        }
        if (kind == Bridge.EVENT_PRE_LOGIN) {
            return LoginEvents.preLogin(this, id, arg);
        }
        if (kind == Bridge.EVENT_LOGIN) {
            return LoginEvents.login(this, id, arg);
        }
        PlayerImpl p = online.get(id);
        if (p == null) {
            return "";
        }
        if (kind == Bridge.EVENT_TAB_COMPLETE) {
            return PlayerEventTable.tabComplete(this, p.api, arg);
        }
        if (kind == Bridge.EVENT_INTERACT_ENTITY || kind == Bridge.EVENT_SHEAR) {
            return MobImpl.fire(api.getPluginManager(), p, kind, arg);
        }
        return Events.fire(api.getPluginManager(), p, kind, arg);
    }

    /** true — команда известна (выполнена или упала с сообщением). */
    boolean command(UUID id, String line) {
        CommandSender sender = id.getMostSignificantBits() == 0 && id.getLeastSignificantBits() == 0
                ? console : online.containsKey(id) ? online.get(id).api : null;
        if (sender == null) {
            return false;
        }
        // PacketType.Play.Client.CHAT_COMMAND: Rust уже принял пакет и позвал
        // Bukkit — отдаём его слушателям ProtocolLib (пока без Netty-канала).
        ProtocolBridge.command(sender, line);
        String label = line.split(" ", 2)[0];
        if (commands.getCommand(label) == null) {
            return false;
        }
        try {
            commands.dispatch(sender, line);
        } catch (CommandException ex) {
            logger.log(Level.SEVERE, "Error executing /" + line, ex);
            sender.sendMessage(Component.text("An internal error occurred while attempting to perform this command",
                    NamedTextColor.RED));
        }
        return true;
    }

    void announce(Component c) {
        Bridge.broadcast(GsonComponentSerializer.gson().serialize(c));
        logger.info(plain(c));
    }

    /** Ключи ванилы, которые сервер сам шлёт: текст для консоли. */
    private static final Map<String, String> CONSOLE_TEXT = Map.of(
            "multiplayer.player.joined", "%s joined the game",
            "multiplayer.player.left", "%s left the game");

    private static final net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer PLAIN =
            net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.builder()
                    .flattener(net.kyori.adventure.text.flattener.ComponentFlattener.basic().toBuilder()
                            .complexMapper(net.kyori.adventure.text.TranslatableComponent.class, (tc, out) -> {
                                String fmt = CONSOLE_TEXT.get(tc.key());
                                if (fmt == null) {
                                    out.accept(Component.text(tc.fallback() != null ? tc.fallback() : tc.key()));
                                    return;
                                }
                                Object[] args = tc.arguments().stream()
                                        .map(a -> PLAIN().serialize(a.asComponent())).toArray();
                                out.accept(Component.text(String.format(fmt, args)));
                            })
                            .build())
                    .build();

    private static net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer PLAIN() {
        return PLAIN;
    }

    /** Компонент как текст для консоли. */
    static String plain(Component c) {
        return PLAIN.serialize(c);
    }

    static Component legacy(String s) {
        return LegacyComponentSerializer.legacySection().deserialize(s);
    }

    // --- Server ---

    public String getName() { return "Chunkwake"; }

    public org.bukkit.inventory.Merchant createMerchant() { return VirtualMerchant.create(null).api; }
    public org.bukkit.inventory.Merchant createMerchant(Component title) {
        if (title == null) {
            throw new IllegalArgumentException("Title cannot be null");
        }
        return VirtualMerchant.create(title).api;
    }
    public org.bukkit.inventory.Merchant createMerchant(String title) {
        return title == null ? createMerchant() : createMerchant(legacy(title));
    }

    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, int size) {
        return PluginInventory.create(h, org.bukkit.event.inventory.InventoryType.CHEST, size, null);
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, int size, String title) {
        return PluginInventory.create(h, org.bukkit.event.inventory.InventoryType.CHEST, size, legacy(title));
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, int size, Component title) {
        return PluginInventory.create(h, org.bukkit.event.inventory.InventoryType.CHEST, size, title);
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, org.bukkit.event.inventory.InventoryType t) {
        return PluginInventory.create(h, t, t.getDefaultSize(), null);
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, org.bukkit.event.inventory.InventoryType t, String title) {
        return PluginInventory.create(h, t, t.getDefaultSize(), legacy(title));
    }
    public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder h, org.bukkit.event.inventory.InventoryType t, Component title) {
        return PluginInventory.create(h, t, t.getDefaultSize(), title);
    }

    public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material m) {
        org.bukkit.block.data.BlockData data = BlockDataImpl.defaults(m.getKey().toString());
        if (data == null) {
            throw new IllegalArgumentException("Cannot get BlockData of non-block Material " + m);
        }
        return data;
    }

    public org.bukkit.block.data.BlockData createBlockData(String data) {
        return BlockDataImpl.parseStrict(data);
    }

    public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material m, String data) {
        return createBlockData(m.getKey() + (data == null ? "" : data));
    }
    /** Сообщение об отказе в правах — как `messages.no-permission` Paper по умолчанию. */
    public Component permissionMessage() {
        return Component.text("I'm sorry, but you do not have permission to perform this command. "
                + "Please contact the server administrators if you believe that this is in error.", NamedTextColor.RED);
    }
    public String getVersion() { return VERSION + "-chunkwake (MC: " + VERSION + ")"; }
    public String getBukkitVersion() { return VERSION + "-R0.1-SNAPSHOT"; }
    public String getMinecraftVersion() { return VERSION; }
    /** TPS за 1, 5 и 15 минут: у Rust одно окно, оно и отдаётся трижды. */
    public double[] getTPS() {
        double tps = tickNumber("TPS:", 20.0);
        return new double[] {tps, tps, tps};
    }
    public int getCurrentTick() {
        try {
            return Integer.parseInt(Bridge.world("tick").trim());
        } catch (RuntimeException error) {
            return 0;
        }
    }
    public double getAverageTickTime() { return tickNumber("MSPT:", 0.0); }

    /** `Server.getTickTimes()`: наносекунды последних тиков (tps-hud). */
    public long[] getTickTimes() {
        double mspt = tickNumber("MSPT:", 0.0);
        long nanos = Math.max(1L, (long) (mspt * 1_000_000.0));
        return new long[] {nanos, nanos, nanos, nanos, nanos};
    }
    public org.bukkit.help.HelpMap getHelpMap() { return help; }

    /** Число после метки в строке Rust `TPS: … MSPT: … interval: …`. */
    private static double tickNumber(String label, double fallback) {
        String[] f = Bridge.world("tps").trim().split(" ");
        for (int i = 0; i + 1 < f.length; i++) {
            if (f[i].equals(label)) {
                try {
                    return Double.parseDouble(f[i + 1]);
                } catch (NumberFormatException e) {
                    return fallback;
                }
            }
        }
        return fallback;
    }
    public org.bukkit.Server.Spigot spigot() { return spigot; }
    public Logger getLogger() { return logger; }
    public PluginManager getPluginManager() { return simple; }
    public org.bukkit.inventory.ItemFactory getItemFactory() { return ItemFactoryImpl.API; }
    public BukkitScheduler getScheduler() { return scheduler.api; }
    public CommandMap getCommandMap() { return commands; }
    public ConsoleCommandSender getConsoleSender() { return console; }
    public boolean isPrimaryThread() { return Thread.currentThread() == mainThread; }
    public io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler getGlobalRegionScheduler() { return folia.global; }
    public io.papermc.paper.threadedregions.scheduler.RegionScheduler getRegionScheduler() { return folia.region; }
    public io.papermc.paper.threadedregions.scheduler.AsyncScheduler getAsyncScheduler() { return folia.async; }
    // Регион один: им владеет главный поток плагинов, как тиковый поток Paper.
    public boolean isGlobalTickThread() { return isPrimaryThread(); }
    public boolean isOwnedByCurrentRegion(World w, io.papermc.paper.math.Position p) {
        return isPrimaryThread() || folia.ownsRegion(w, p.blockX(), p.blockZ());
    }
    public boolean isOwnedByCurrentRegion(World w, io.papermc.paper.math.Position p, int r) {
        return isPrimaryThread() || ownsBlockArea(w, p.blockX() - r, p.blockZ() - r, p.blockX() + r, p.blockZ() + r);
    }
    public boolean isOwnedByCurrentRegion(org.bukkit.Location l) {
        return l.getWorld() != null && (isPrimaryThread() || folia.ownsRegion(l.getWorld(), l.getBlockX(), l.getBlockZ()));
    }
    public boolean isOwnedByCurrentRegion(org.bukkit.Location l, int r) {
        return l.getWorld() != null
                && (isPrimaryThread() || ownsBlockArea(l.getWorld(), l.getBlockX() - r, l.getBlockZ() - r,
                        l.getBlockX() + r, l.getBlockZ() + r));
    }
    public boolean isOwnedByCurrentRegion(World w, int cx, int cz) {
        return isPrimaryThread() || folia.ownsRegionChunk(w, cx, cz);
    }
    public boolean isOwnedByCurrentRegion(World w, int cx, int cz, int r) {
        return isPrimaryThread() || (folia.ownsRegionChunk(w, cx, cz)
                && folia.ownsRegionChunk(w, cx + r, cz + r));
    }
    public boolean isOwnedByCurrentRegion(World w, int x0, int z0, int x1, int z1) {
        return isPrimaryThread() || ownsBlockArea(w, Math.min(x0, x1), Math.min(z0, z1),
                Math.max(x0, x1), Math.max(z0, z1));
    }
    public boolean isOwnedByCurrentRegion(org.bukkit.entity.Entity e) {
        org.bukkit.Location at = e.getLocation();
        return at.getWorld() != null && (isPrimaryThread() || folia.ownsRegion(at.getWorld(), at.getBlockX(), at.getBlockZ()));
    }

    private boolean ownsBlockArea(World w, int x0, int z0, int x1, int z1) {
        return folia.ownsRegionChunk(w, x0 >> 4, z0 >> 4)
                && folia.ownsRegionChunk(w, x1 >> 4, z1 >> 4);
    }
    public int getMaxPlayers() { return intProperty("max-players", 20); }
    public boolean getOnlineMode() { return property("online-mode", "true").equals("true"); }
    public int getPort() { return intProperty("server-port", 25565); }
    public String getIp() { return property("server-ip", ""); }
    public String getMotd() { return property("motd", "A Minecraft Server"); }
    private final io.papermc.paper.configuration.ServerConfiguration serverConfig =
            io.papermc.paper.configuration.ServerConfiguration.EMPTY;

    /** Paper API: {@code Bukkit.getServerConfig()}. */
    public io.papermc.paper.configuration.ServerConfiguration getServerConfig() {
        return this.serverConfig;
    }

    /** Paper {@code CraftServer.syncCommands()}: у нас команды ведёт Rust. */
    public void syncCommands() {
    }

    /** Paper API: {@code Server.createBossBar(...)}. */
    public org.bukkit.boss.BossBar createBossBar(String title,
            org.bukkit.boss.BarColor color, org.bukkit.boss.BarStyle style,
            org.bukkit.boss.BarFlag... flags) {
        return new BossBarImpl(title, color, style, flags);
    }

    /** Paper API: keyed-вариант {@code createBossBar}. */
    public org.bukkit.boss.KeyedBossBar createBossBar(org.bukkit.NamespacedKey key,
            String title, org.bukkit.boss.BarColor color, org.bukkit.boss.BarStyle style,
            org.bukkit.boss.BarFlag... flags) {
        var bar = new KeyedBossBarImpl(key, title, color, style, flags);
        this.bossBars.put(key, bar);
        return bar;
    }

    private final java.util.Map<org.bukkit.NamespacedKey, org.bukkit.boss.KeyedBossBar> bossBars =
            new java.util.concurrent.ConcurrentHashMap<>();

    public org.bukkit.boss.KeyedBossBar getBossBar(org.bukkit.NamespacedKey key) { return this.bossBars.get(key); }

    public java.util.Iterator<org.bukkit.boss.KeyedBossBar> getBossBars() {
        return java.util.List.copyOf(this.bossBars.values()).iterator();
    }

    public boolean removeBossBar(org.bukkit.NamespacedKey key) {
        var bar = this.bossBars.remove(key);
        if (bar != null) {
            bar.removeAll();
        }
        return bar != null;
    }

    // --- настройки из server.properties ---

    /** Правка до перезапуска: файл не меняется, как и у Paper. */
    private synchronized void override(String key, String value) {
        property(key, "");
        properties.setProperty(key, value);
    }

    public void setMaxPlayers(int max) {
        if (max < 0) {
            throw new IllegalArgumentException("maxPlayers must be >= 0");
        }
        override("max-players", Integer.toString(max));
        Bridge.world("srv listing max " + max);
    }

    /** Приветствие компонентом; {@code null} — из {@code server.properties}. */
    private volatile Component motd;

    public Component motd() { return motd != null ? motd : legacy(getMotd()); }

    public void motd(Component motd) {
        this.motd = java.util.Objects.requireNonNull(motd, "motd");
        override("motd", net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection()
                .serialize(motd));
        Bridge.world("srv listing motd " + GsonComponentSerializer.gson().serialize(motd));
    }

    public void setMotd(String motd) { motd(legacy(motd)); }

    public void setDefaultGameMode(org.bukkit.GameMode mode) {
        if (mode == null) {
            throw new IllegalArgumentException("GameMode cannot be null");
        }
        override("gamemode", mode.name().toLowerCase(java.util.Locale.ROOT));
        Bridge.world("srv gamemode " + mode.ordinal());
    }

    public void setWhitelistEnforced(boolean value) { override("enforce-whitelist", Boolean.toString(value)); }

    public void setSpawnRadius(int value) { override("spawn-protection", Integer.toString(value)); }

    /** {@code CraftEntityFactory}: снимок из строки NBT с ключом {@code id}. */
    public org.bukkit.entity.EntityFactory getEntityFactory() {
        return snbt -> {
            var tags = ItemNbtCodec.compoundToMap(net.minecraft.nbt.TagParser.parseCompoundFully(snbt));
            var type = tags.get("id") instanceof String id
                    ? org.bukkit.Registry.ENTITY_TYPE.get(org.bukkit.NamespacedKey.fromString(id)) : null;
            if (type == null) {
                throw new IllegalArgumentException("Could not create Entity from NBT: " + snbt);
            }
            return new SnapshotImpl(type, tags).api;
        };
    }

    /** {@code null} — такой таблицы в датапаках нет. */
    public org.bukkit.loot.LootTable getLootTable(org.bukkit.NamespacedKey key) {
        return "0".equals(Bridge.world("srv loottable " + key).trim()) ? null : TileNbt.lootTable(key.toString());
    }

    public com.destroystokyo.paper.entity.ai.MobGoals getMobGoals() { return MobGoalsImpl.INSTANCE; }

    public boolean isTickingWorlds() { return false; }

    public boolean isPaused() { return !Bridge.world("srv pause").isEmpty(); }

    public org.bukkit.GameMode getDefaultGameMode() {
        String mode = property("gamemode", "survival").toUpperCase(java.util.Locale.ROOT);
        for (org.bukkit.GameMode value : org.bukkit.GameMode.values()) {
            if (value.name().equals(mode) || String.valueOf(value.getValue()).equals(mode)) {
                return value;
            }
        }
        return org.bukkit.GameMode.SURVIVAL;
    }

    public boolean getAllowEnd() { return true; }
    public boolean getGenerateStructures() { return property("generate-structures", "true").equals("true"); }
    public String getWorldType() { return property("level-type", "DEFAULT"); }
    public int getMaxWorldSize() { return intProperty("max-world-size", 29999984); }
    public boolean getHideOnlinePlayers() { return property("hide-online-players", "false").equals("true"); }
    public int getIdleTimeout() { return intProperty("player-idle-timeout", 0); }
    public String getUpdateFolder() { return "update"; }
    public java.io.File getUpdateFolderFile() {
        return new java.io.File(getPluginsFolder(), getUpdateFolder());
    }


    // --- рецепты ---

    public boolean addRecipe(org.bukkit.inventory.Recipe recipe) { return Recipes.add(recipe, false); }
    public boolean addRecipe(org.bukkit.inventory.Recipe recipe, boolean resend) {
        return Recipes.add(recipe, resend);
    }
    public boolean addRecipes(Iterable<org.bukkit.inventory.Recipe> recipes) {
        boolean all = true;
        for (org.bukkit.inventory.Recipe recipe : recipes) {
            all &= Recipes.add(recipe, false);
        }
        Recipes.sync();
        return all;
    }
    public List<org.bukkit.inventory.Recipe> getRecipesFor(org.bukkit.inventory.ItemStack result) {
        return Recipes.producing(result);
    }
    public org.bukkit.inventory.Recipe getRecipe(org.bukkit.NamespacedKey key) { return Recipes.get(key); }
    public org.bukkit.inventory.Recipe getCraftingRecipe(org.bukkit.inventory.ItemStack[] matrix, World world) {
        return Recipes.matching(matrix);
    }
    public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] matrix,
            World world, Player player) {
        return Recipes.craftResult(matrix);
    }
    public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] matrix,
            World world) {
        return Recipes.craftResult(matrix);
    }
    public java.util.Iterator<org.bukkit.inventory.Recipe> recipeIterator() { return Recipes.iterator(); }
    public void clearRecipes() { Recipes.clear(); }
    public void resetRecipes() { Recipes.reset(); }
    public void updateRecipes() { Recipes.sync(); }
    public boolean hasRecipe(org.bukkit.NamespacedKey key) { return Recipes.has(key); }
    public boolean removeRecipe(org.bukkit.NamespacedKey key) { return Recipes.remove(key); }
    public boolean removeRecipe(org.bukkit.NamespacedKey key, boolean resend) {
        boolean removed = Recipes.remove(key);
        if (removed && resend) {
            Recipes.sync();
        }
        return removed;
    }
    public boolean removeRecipes(Iterable<org.bukkit.NamespacedKey> keys) {
        boolean any = false;
        for (org.bukkit.NamespacedKey key : keys) {
            any |= Recipes.remove(key);
        }
        if (any) {
            Recipes.sync();
        }
        return any;
    }

    public World getRespawnWorld() { return getWorlds().get(0); }
    @SuppressWarnings("deprecation")
    public String getShutdownMessage() {
        return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection()
                .serialize(shutdownMessage());
    }
    public net.kyori.adventure.text.Component shutdownMessage() {
        return net.kyori.adventure.text.Component.translatable("multiplayer.disconnect.server_shutdown");
    }

    public java.util.Map<String, String[]> getCommandAliases() { return new java.util.HashMap<>(); }

    // --- действия через команды сервера: состояние там одно ---

    private void console(String line) {
        dispatchCommand(getConsoleSender(), line);
    }

    public void savePlayers() { console("save-all"); }
    /** Скрипта перезапуска нет: как Paper без него, просто останавливаемся. */
    public void restart() { console("stop"); }
    public void shutdown() { console("stop"); }
    public void setWhitelist(boolean value) { console(value ? "whitelist on" : "whitelist off"); }
    public void reloadWhitelist() { console("whitelist reload"); }
    public void setIdleTimeout(int minutes) { console("setidletimeout " + minutes); }
    public void banIP(String address) { console("ban-ip " + address); }
    public void banIP(java.net.InetAddress address) { banIP(address.getHostAddress()); }
    public void unbanIP(String address) { console("pardon-ip " + address); }
    public void unbanIP(java.net.InetAddress address) { unbanIP(address.getHostAddress()); }

    // --- игроки и рассылка ---

    public Iterable<? extends net.kyori.adventure.audience.Audience> audiences() {
        java.util.List<net.kyori.adventure.audience.Audience> out = new java.util.ArrayList<>(getOnlinePlayers());
        out.add(getConsoleSender());
        return out;
    }

    public int broadcast(Component message, String permission) {
        int sent = 0;
        for (var player : getOnlinePlayers()) {
            if (player.hasPermission(permission)) {
                player.sendMessage(message);
                sent++;
            }
        }
        var console = getConsoleSender();
        if (console.hasPermission(permission)) {
            console.sendMessage(message);
            sent++;
        }
        return sent;
    }

    /** Как {@code CraftServer.matchPlayer}: точное имя или все с таким вхождением. */
    public java.util.List<Player> matchPlayer(String partial) {
        String needle = partial.toLowerCase(java.util.Locale.ROOT);
        java.util.List<Player> out = new java.util.ArrayList<>();
        for (Player player : getOnlinePlayers()) {
            String name = player.getName().toLowerCase(java.util.Locale.ROOT);
            if (name.equals(needle)) {
                return new java.util.ArrayList<>(java.util.List.of(player));
            }
            if (name.contains(needle)) {
                out.add(player);
            }
        }
        return out;
    }

    public UUID getPlayerUniqueId(String name) {
        var player = getOfflinePlayer(name);
        return player == null ? null : player.getUniqueId();
    }

    public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material material,
            java.util.function.Consumer<? super org.bukkit.block.data.BlockData> consumer) {
        var data = createBlockData(material);
        if (consumer != null) {
            consumer.accept(data);
        }
        return data;
    }

    public int getViewDistance() { return intProperty("view-distance", 10); }
    public int getSimulationDistance() { return intProperty("simulation-distance", 10); }
    public boolean getAllowNether() { return property("allow-nether", "true").equals("true"); }
    public boolean getAllowFlight() { return property("allow-flight", "false").equals("true"); }
    public boolean isHardcore() { return property("hardcore", "false").equals("true"); }
    public org.bukkit.util.CachedServerIcon loadServerIcon(java.io.File file) throws Exception {
        java.awt.image.BufferedImage image = javax.imageio.ImageIO.read(file);
        if (image == null) {
            throw new IllegalArgumentException("Not an image: " + file);
        }
        return loadServerIcon(image);
    }

    public org.bukkit.util.CachedServerIcon loadServerIcon(java.awt.image.BufferedImage image) throws Exception {
        return PlayerEventTable.icon(image);
    }

    /** `server-icon.png` из корня сервера; нет файла — пустой значок. */
    public org.bukkit.util.CachedServerIcon getServerIcon() {
        java.nio.file.Path dir = levelDirectory == null ? null : levelDirectory.getParent();
        java.io.File root = dir == null ? new java.io.File("server-icon.png") : dir.resolve("server-icon.png").toFile();
        try {
            return root.isFile() ? loadServerIcon(root) : Stub.of(org.bukkit.util.CachedServerIcon.class,
                    new PlayerEventTable.Icon(null));
        } catch (Exception e) {
            logger.log(Level.WARNING, "Could not load server-icon.png", e);
            return Stub.of(org.bukkit.util.CachedServerIcon.class, new PlayerEventTable.Icon(null));
        }
    }

    public boolean hasWhitelist() { return property("white-list", "false").equals("true"); }

    /** `server.properties` рабочего каталога (JVM живёт в процессе сервера). */
    private java.util.Properties properties;

    private synchronized String property(String key, String fallback) {
        if (properties == null) {
            properties = new java.util.Properties();
            try (var in = java.nio.file.Files.newBufferedReader(java.nio.file.Path.of("server.properties"))) {
                properties.load(in);
            } catch (java.io.IOException | RuntimeException e) {
                logger.fine("server.properties: " + e);
            }
        }
        return properties.getProperty(key, fallback).trim();
    }

    private int intProperty(String key, int fallback) {
        try {
            return Integer.parseInt(property(key, String.valueOf(fallback)));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }
    public List<World> getWorlds() {
        return worlds().values().stream()
                .filter(w -> !w.isUnloaded())
                .map(w -> w.api).toList();
    }

    /** {@code Server#getEntity(UUID)}: ищет по загруженным измерениям. */
    public org.bukkit.entity.Entity getEntity(UUID uuid) {
        if (uuid == null) {
            return null;
        }
        for (World world : getWorlds()) {
            WorldImpl impl = WorldImpl.of(world);
            org.bukkit.entity.Entity entity = impl == null ? null : impl.getEntity(uuid);
            if (entity != null) {
                return entity;
            }
        }
        return null;
    }

    /** `CraftServer.createWorld` -> `WorldCreator.createWorld`. */
    public World createWorld(org.bukkit.WorldCreator creator) {
        if (creator == null || creator.name() == null || creator.name().isBlank()) {
            return null;
        }
        // `CraftServer.createWorld`: загруженный мир возвращается как есть.
        World loaded = getWorld(creator.name());
        if (loaded == null) {
            loaded = getWorld(creator.key());
        }
        if (loaded != null) {
            return loaded;
        }
        // Параметры `WorldCreator` уходят в Rust одним JSON: имя может
        // содержать пробелы, а generatorSettings — произвольный JSON.
        com.google.gson.JsonObject request = new com.google.gson.JsonObject();
        request.addProperty("name", creator.name());
        request.addProperty("seed", creator.seed());
        World.Environment environment = creator.environment();
        request.addProperty("environment", environment == null ? "NORMAL" : environment.name());
        org.bukkit.WorldType type = creator.type();
        request.addProperty("type", type == null ? "NORMAL" : type.name());
        String settings = creator.generatorSettings();
        if (settings != null && !settings.isEmpty()) {
            request.addProperty("generatorSettings", settings);
        }
        org.bukkit.generator.ChunkGenerator generator = creator.generator();
        String key = Bridge.world("createworld " + request);
        if (key == null || key.isBlank()) {
            logger.warning("createWorld: Rust не выдал слот для " + creator.name());
            return null;
        }
        synchronized (this) {
            worlds = null;
        }
        WorldImpl created = worlds().get(key);
        if (created == null) {
            logger.warning("createWorld: мир " + key + " не появился в worlds");
            return null;
        }
        try {
            java.nio.file.Path folder = created.getWorldPath();
            java.nio.file.Files.createDirectories(folder);
            java.nio.file.Path source = levelDirectory.resolve("level.dat");
            if (java.nio.file.Files.isRegularFile(source)) {
                java.nio.file.Files.copy(source, folder.resolve("level.dat"),
                        java.nio.file.StandardCopyOption.REPLACE_EXISTING);
            }
        } catch (java.io.IOException e) {
            logger.warning("createWorld: не создан каталог " + created.getWorldPath() + ": " + e);
        }
        if (generator != null) {
            // Rust зовёт Java-генератор синхронно из потока генерации чанка;
            // после регистрации включаем его для мира в Rust.
            ChunkGeneratorHost.register(key, generator, created.api, creator.biomeProvider());
        }
        // Paper: `WorldInitEvent` и `WorldLoadEvent` после того, как мир и его
        // каталог готовы. События идут в потоке плагина, вызвавшего createWorld.
        fireWorldLoad(created, generator);
        return created.api;
    }

    /** Paper-события создания мира: `WorldInitEvent`, затем `WorldLoadEvent`. */
    void fireWorldLoad(WorldImpl created) { fireWorldLoad(created, null); }

    private void fireWorldLoad(WorldImpl created, org.bukkit.generator.ChunkGenerator generator) {
        callWorldEvent(new org.bukkit.event.world.WorldInitEvent(created.api));
        created.initialSpawn(generator);
        callWorldEvent(new org.bukkit.event.world.WorldLoadEvent(created.api));
    }

    /**
     * Вызов события мира: ошибки слушателей логируются и не прерывают
     * выгрузку/создание, как в {@code SimplePluginManager.callEvent}.
     */
    private void callWorldEvent(org.bukkit.event.Event event) {
        try {
            plugins.callEvent(event);
        } catch (Throwable t) {
            logger.log(java.util.logging.Level.SEVERE,
                    "Could not pass event " + event.getEventName(), t);
        }
    }

    public boolean unloadWorld(String name, boolean save) {
        WorldImpl target = worlds().values().stream()
                .filter(w -> w.getName().equals(name))
                .findFirst()
                .orElse(null);
        return target != null && unloadWorld(target.api, save);
    }

    public boolean unloadWorld(World world, boolean save) {
        WorldImpl impl = WorldImpl.of(world);
        // Оверворлд/Ад/Край Rust не выгружает: событие им не шлём.
        if (impl == null || impl.isUnloaded() || !impl.isDynamic()) {
            return false;
        }
        // Paper: `WorldUnloadEvent` до выгрузки, отмена оставляет мир загруженным.
        org.bukkit.event.world.WorldUnloadEvent event =
                new org.bukkit.event.world.WorldUnloadEvent(impl.api);
        callWorldEvent(event);
        if (event.isCancelled()) {
            return false;
        }
        boolean ok = "1".equals(Bridge.world("unloadworld " + impl.dim).trim());
        if (ok) {
            ChunkGeneratorHost.unregister(impl.dim);
            // Оставляем объект в UID-таблице: Multiverse валидирует папку
            // удаляемого мира через Bukkit.getWorld(uid) уже после unload.
            // getWorld(String)/getWorlds() его скрывают.
            impl.markUnloaded();
        }
        return ok;
    }

    /**
     * Каталог мира (в 26.3 `Server.getWorldContainer()` устарел в пользу этого):
     * BlueMap читает отсюда `level.dat` и `region/`.
     */
    public java.nio.file.Path getLevelDirectory() {
        // BlueMap берёт этот путь как КАТАЛОГ МИРА и прибавляет к нему
        // `region/` или `dimensions/minecraft/<измерение>`. Поэтому здесь
        // каталог мира, а не родительский каталог сервера.
        Bridge.log(3, "api: getLevelDirectory -> " + levelDirectory);
        return levelDirectory;
    }

    public File getWorldContainer() { return levelDirectory.getParent().toFile(); }

    /** `Server.getPluginsFolder()` (faststats в InvSee++, метрики плагинов). */
    public File getPluginsFolder() { return pluginsDir; }

    public World getWorld(String name) {
        for (WorldImpl w : worlds().values()) {
            if (!w.isUnloaded() && w.getName().equals(name)) {
                return w.api;
            }
        }
        return null;
    }

    public World getWorld(UUID uid) {
        for (WorldImpl w : worlds().values()) {
            if (w.getUID().equals(uid)) {
                return w.api;
            }
        }
        return null;
    }

    public World getWorld(org.bukkit.NamespacedKey key) {
        WorldImpl w = key == null ? null : worlds().get(key.toString());
        return w == null || w.isUnloaded() ? null : w.api;
    }

    public World getWorld(net.kyori.adventure.key.Key key) {
        WorldImpl w = key == null ? null : worlds().get(key.asString());
        return w == null || w.isUnloaded() ? null : w.api;
    }

    public Collection<? extends Player> getOnlinePlayers() {
        return online.values().stream().map(p -> p.api).toList();
    }

    /** {@link PlayerImpl} по API-объекту: {@code CraftPlayer} — не Proxy, {@link Stub#impl} его не видит. */
    PlayerImpl playerImpl(Player player) {
        return player == null ? null : online.get(player.getUniqueId());
    }

    /** Как {@code CraftServer.createProfile}: профиль онлайн-игрока берёт его свойства. */
    public com.destroystokyo.paper.profile.PlayerProfile createProfile(UUID id) {
        return createProfile(id, null);
    }

    public com.destroystokyo.paper.profile.PlayerProfile createProfile(String name) {
        return createProfile(null, name);
    }

    public com.destroystokyo.paper.profile.PlayerProfile createProfile(UUID id, String name) {
        PlayerImpl p = id != null ? online.get(id) : null;
        if (p != null && (name == null || name.equals(p.name))) {
            return p.getPlayerProfile();
        }
        return createProfileExact(id, name);
    }

    public com.destroystokyo.paper.profile.PlayerProfile createProfileExact(UUID id, String name) {
        if (id == null && name == null) {
            throw new IllegalArgumentException("Name and ID cannot both be null");
        }
        return new ProfileImpl(id, name);
    }

    public org.bukkit.scoreboard.ScoreboardManager getScoreboardManager() {
        return this.scoreboards.api;
    }

    /** {@code Bukkit.getScoreboardCriteria(name)}: имя критерия и его свойства. */
    public org.bukkit.scoreboard.Criteria getScoreboardCriteria(String name) {
        return CriteriaImpl.of(name);
    }

    /** Главный счётчик для {@code Player.getScoreboard()} и тестов. */
    ScoreboardImpl mainScoreboard() {
        return this.scoreboards.mainImpl();
    }

    public Player getPlayer(UUID id) {
        PlayerImpl p = online.get(id);
        return p == null ? null : p.api;
    }

    PlayerImpl playerById(UUID id) {
        return online.get(id);
    }

    /** `Server.getOfflinePlayer(UUID)`: онлайн-игрок или офлайн-обёртка. */
    public org.bukkit.OfflinePlayer getOfflinePlayer(UUID id) {
        Player online = getPlayer(id);
        if (online != null) {
            return online;
        }
        return new OfflinePlayerImpl(this, id, knownNames.get(id)).api;
    }

    /** `Server.getOfflinePlayer(String)`: как в offline-режиме (`OfflinePlayer:<имя>`). */
    public org.bukkit.OfflinePlayer getOfflinePlayer(String name) {
        Player online = getPlayerExact(name);
        if (online != null) {
            return online;
        }
        for (Map.Entry<UUID, String> e : knownNames.entrySet()) {
            if (e.getValue().equalsIgnoreCase(name)) {
                return new OfflinePlayerImpl(this, e.getKey(), e.getValue()).api;
            }
        }
        UUID id = UUID.nameUUIDFromBytes(
                ("OfflinePlayer:" + name).getBytes(java.nio.charset.StandardCharsets.UTF_8));
        knownNames.put(id, name);
        return new OfflinePlayerImpl(this, id, name).api;
    }

    /** `Server.getOfflinePlayerIfCached(String)`: только известные имена. */
    public org.bukkit.OfflinePlayer getOfflinePlayerIfCached(String name) {
        Player online = getPlayerExact(name);
        if (online != null) {
            return online;
        }
        for (Map.Entry<UUID, String> e : knownNames.entrySet()) {
            if (e.getValue().equalsIgnoreCase(name)) {
                return new OfflinePlayerImpl(this, e.getKey(), e.getValue()).api;
            }
        }
        return null;
    }

    public org.bukkit.OfflinePlayer[] getOfflinePlayers() {
        java.util.List<org.bukkit.OfflinePlayer> out = new java.util.ArrayList<>();
        for (Map.Entry<UUID, String> e : knownNames.entrySet()) {
            if (getPlayer(e.getKey()) == null) {
                out.add(new OfflinePlayerImpl(this, e.getKey(), e.getValue()).api);
            }
        }
        return out.toArray(new org.bukkit.OfflinePlayer[0]);
    }

    /** Записи `ops.json`/`whitelist.json` из корня сервера (без Rust). */
    private java.util.List<com.google.gson.JsonObject> accessEntries(String name) {
        java.nio.file.Path root = levelDirectory == null ? null : levelDirectory.getParent();
        java.nio.file.Path file = root == null ? null : root.resolve(name);
        if (file == null || !java.nio.file.Files.isRegularFile(file)) {
            return java.util.List.of();
        }
        try {
            com.google.gson.JsonElement parsed = com.google.gson.JsonParser.parseString(
                    java.nio.file.Files.readString(file, java.nio.charset.StandardCharsets.UTF_8));
            if (!parsed.isJsonArray()) {
                return java.util.List.of();
            }
            java.util.List<com.google.gson.JsonObject> out = new java.util.ArrayList<>();
            for (com.google.gson.JsonElement e : parsed.getAsJsonArray()) {
                if (e.isJsonObject()) {
                    out.add(e.getAsJsonObject());
                }
            }
            return out;
        } catch (Exception e) {
            return java.util.List.of();
        }
    }

    private org.bukkit.OfflinePlayer accessPlayer(com.google.gson.JsonObject entry) {
        String name = entry.has("name") ? entry.get("name").getAsString() : null;
        if (entry.has("uuid")) {
            try {
                UUID id = UUID.fromString(entry.get("uuid").getAsString());
                return new OfflinePlayerImpl(this, id, name).api;
            } catch (IllegalArgumentException ignored) {
                // битая запись — пробуем по имени ниже
            }
        }
        return name == null ? null : getOfflinePlayer(name);
    }

    public java.util.Set<org.bukkit.OfflinePlayer> getOperators() {
        java.util.Set<org.bukkit.OfflinePlayer> out = new java.util.LinkedHashSet<>();
        for (com.google.gson.JsonObject entry : accessEntries("ops.json")) {
            int level = entry.has("level") ? entry.get("level").getAsInt() : 4;
            if (level <= 0) {
                continue;
            }
            org.bukkit.OfflinePlayer player = accessPlayer(entry);
            if (player != null) {
                out.add(player);
            }
        }
        return out;
    }

    public java.util.Set<org.bukkit.OfflinePlayer> getWhitelistedPlayers() {
        java.util.Set<org.bukkit.OfflinePlayer> out = new java.util.LinkedHashSet<>();
        for (com.google.gson.JsonObject entry : accessEntries("whitelist.json")) {
            org.bukkit.OfflinePlayer player = accessPlayer(entry);
            if (player != null) {
                out.add(player);
            }
        }
        return out;
    }

    // ----- достижения, карты, граница, тики, селекторы

    public org.bukkit.advancement.Advancement getAdvancement(org.bukkit.NamespacedKey key) {
        return Advancements.get(java.util.Objects.requireNonNull(key, "key"));
    }

    public java.util.Iterator<org.bukkit.advancement.Advancement> advancementIterator() {
        return Advancements.iterator();
    }

    public org.bukkit.WorldBorder createWorldBorder() { return new WorldBorderImpl(null); }

    private final org.bukkit.ServerTickManager tickManager = new TickManagerImpl();
    public org.bukkit.ServerTickManager getServerTickManager() { return tickManager; }

    public org.bukkit.map.MapView getMap(int id) {
        return Bridge.world("mapview " + id).isBlank() ? null : MapViewImpl.of(id);
    }

    public org.bukkit.map.MapView createMap(World world) {
        return MapViewImpl.of(Integer.parseInt(WorldImpl.request(world, "srv map").trim()));
    }

    /** {@code Bukkit.selectEntities}: селектор глазами отправителя. */
    public List<org.bukkit.entity.Entity> selectEntities(CommandSender sender, String selector) {
        org.bukkit.Location at = sender instanceof org.bukkit.entity.Entity e ? e.getLocation()
                : sender instanceof org.bukkit.command.BlockCommandSender b ? b.getBlock().getLocation()
                : getWorlds().get(0).getSpawnLocation();
        String who = sender instanceof Player p ? p.getUniqueId().toString() : "-";
        String reply = WorldImpl.request(at.getWorld(), "srv select " + who + " " + at.getX() + " " + at.getY() + " "
                + at.getZ() + " " + at.getYaw() + " " + at.getPitch() + " " + selector);
        if (reply.startsWith("!")) {
            throw new IllegalArgumentException("Could not parse selector: " + selector);
        }
        List<org.bukkit.entity.Entity> out = new java.util.ArrayList<>();
        for (String line : reply.split("\n")) {
            org.bukkit.entity.Entity e = line.isBlank() ? null : getEntity(UUID.fromString(line.trim()));
            if (e != null) {
                out.add(e);
            }
        }
        return out;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public <B extends org.bukkit.BanList<?>> B getBanList(io.papermc.paper.ban.BanListType<B> type) {
        return (B) getBanList(type == (io.papermc.paper.ban.BanListType) io.papermc.paper.ban.BanListType.IP
                ? org.bukkit.BanList.Type.IP : org.bukkit.BanList.Type.PROFILE);
    }

    public org.bukkit.profile.PlayerProfile createPlayerProfile(UUID id) { return createProfile(id); }
    public org.bukkit.profile.PlayerProfile createPlayerProfile(String name) { return createProfile(name); }
    public org.bukkit.profile.PlayerProfile createPlayerProfile(UUID id, String name) {
        return createProfile(id, name);
    }

    // ----- настройки сервера

    /** Лимиты появления мобов ({@code spawn-limits} в {@code bukkit.yml}). */
    public int getSpawnLimit(org.bukkit.entity.SpawnCategory category) { return SpawnRules.limit("*", category); }

    public int getTicksPerSpawns(org.bukkit.entity.SpawnCategory category) {
        return (int) SpawnRules.period("*", category);
    }

    public int getSpawnRadius() { return intProperty("spawn-protection", 16); }
    public boolean isWhitelistEnforced() { return property("enforce-whitelist", "false").equals("true"); }
    public boolean isEnforcingSecureProfiles() {
        return getOnlineMode() && property("enforce-secure-profile", "true").equals("true");
    }
    public boolean isAcceptingTransfers() { return property("accepts-transfers", "false").equals("true"); }
    public boolean isLoggingIPs() { return property("log-ips", "true").equals("true"); }
    public boolean forcesDefaultGameMode() { return property("force-gamemode", "false").equals("true"); }
    public String getResourcePack() { return property("resource-pack", ""); }
    public String getResourcePackHash() { return property("resource-pack-sha1", "").toUpperCase(java.util.Locale.ROOT); }
    public String getResourcePackPrompt() { return property("resource-pack-prompt", ""); }
    public boolean isResourcePackRequired() { return property("require-resource-pack", "false").equals("true"); }
    public int getMaxChainedNeighborUpdates() { return intProperty("max-chained-neighbor-updates", 1000000); }
    /** Paper по умолчанию пустой сервер не останавливает. */
    private volatile Integer pauseSeconds;
    private final java.util.Set<String> pauseHolds = java.util.concurrent.ConcurrentHashMap.newKeySet();
    public int getPauseWhenEmptyTime() {
        Integer own = pauseSeconds;
        return own != null ? own : intProperty("pause-when-empty-seconds", -1);
    }
    public void setPauseWhenEmptyTime(int seconds) {
        pauseSeconds = seconds;
        Bridge.world("srv pause " + seconds + " " + pauseHolds.size());
    }
    public void allowPausing(org.bukkit.plugin.Plugin plugin, boolean allow) {
        if (allow) pauseHolds.remove(plugin.getName()); else pauseHolds.add(plugin.getName());
        Bridge.world("srv pause " + getPauseWhenEmptyTime() + " " + pauseHolds.size());
    }
    public long getConnectionThrottle() { return -1; }
    public org.bukkit.ServerLinks getServerLinks() { return Links.server(); }
    public org.bukkit.Warning.WarningState getWarningState() { return org.bukkit.Warning.WarningState.DEFAULT; }
    public boolean suggestPlayerNamesWhenNullTabCompletions() { return true; }
    public String getPermissionMessage() { return LEGACY_DENIED; }
    private static final String LEGACY_DENIED = "\u00a7cI'm sorry, but you do not have permission to perform this "
            + "command. Please contact the server administrators if you believe that this is in error.";
    public List<String> getInitialEnabledPacks() {
        return List.of(property("initial-enabled-packs", "vanilla").split(","));
    }
    public List<String> getInitialDisabledPacks() {
        String packs = property("initial-disabled-packs", "");
        return packs.isEmpty() ? List.of() : List.of(packs.split(","));
    }

    /** `Server.getBanList`: NAME/IP; PROFILE обслуживает тот же файл имён. */
    public org.bukkit.BanList<?> getBanList(org.bukkit.BanList.Type type) {
        if (type == null) {
            return null;
        }
        org.bukkit.BanList.Type key = type == org.bukkit.BanList.Type.PROFILE
                ? org.bukkit.BanList.Type.NAME : type;
        return banLists.computeIfAbsent(key, kind -> new BanListImpl(this, kind));
    }

    /** `Server.getIPBans`: цели из `banned-ips.json` (просроченные остаются до pardon). */
    public java.util.Set<String> getIPBans() {
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        org.bukkit.BanList<?> bans = getBanList(org.bukkit.BanList.Type.IP);
        if (bans == null) {
            return out;
        }
        for (Object raw : bans.getEntries()) {
            if (raw instanceof org.bukkit.BanEntry entry && entry.getTarget() != null) {
                out.add(entry.getTarget());
            }
        }
        return out;
    }

    public java.util.Set<org.bukkit.OfflinePlayer> getBannedPlayers() {
        java.util.Set<org.bukkit.OfflinePlayer> out = new java.util.LinkedHashSet<>();
        org.bukkit.BanList<?> bans = getBanList(org.bukkit.BanList.Type.NAME);
        if (bans == null) {
            return out;
        }
        for (Object raw : bans.getEntries()) {
            if (!(raw instanceof org.bukkit.BanEntry entry)) {
                continue;
            }
            String target = entry.getTarget();
            if (target == null || target.isBlank()) {
                continue;
            }
            try {
                out.add(getOfflinePlayer(UUID.fromString(target)));
            } catch (IllegalArgumentException ignored) {
                out.add(getOfflinePlayer(target));
            }
        }
        return out;
    }

    /** Имя по UUID из кэша входов (для `OfflinePlayer.getName`). */
    String nameOf(UUID id) {
        PlayerImpl p = online.get(id);
        return p != null ? p.name : knownNames.get(id);
    }

    boolean hasPlayed(UUID id) {
        return knownNames.containsKey(id);
    }

    long lastSeen(UUID id) {
        return seen.getOrDefault(id, 0L);
    }

    com.destroystokyo.paper.profile.PlayerProfile profile(UUID id, String name) {
        return createProfile(id, name);
    }

    org.bukkit.profile.PlayerProfile bukkitProfile(UUID id, String name) {
        return createProfile(id, name);
    }

    public Player getPlayerExact(String name) {
        for (PlayerImpl p : online.values()) {
            if (p.name.equalsIgnoreCase(name)) return p.api;
        }
        return null;
    }

    public Player getPlayer(String name) {
        Player exact = getPlayerExact(name);
        if (exact != null) return exact;
        String lower = name.toLowerCase(java.util.Locale.ROOT);
        for (PlayerImpl p : online.values()) {
            if (p.name.toLowerCase(java.util.Locale.ROOT).startsWith(lower)) return p.api;
        }
        return null;
    }

    public PluginCommand getPluginCommand(String name) {
        return commands.getCommand(name) instanceof PluginCommand pc ? pc : null;
    }

    /**
     * Событие {@code LifecycleEvents.COMMANDS}: плагин получает регистратор и
     * складывает туда свои команды.
     *
     * <p>Paper зовёт обработчик в фазе загрузки плагинов; у нас этой фазы нет,
     * поэтому событие наступает в момент подписки — плагин получает регистратор
     * сразу, а команды попадают в игру тем же порядком, что и из {@code plugin.yml}.
     */
    /** Отложенные обработчики {@code LifecycleEvents.COMMANDS}. */
    private final java.util.List<Runnable> pendingCommands = new java.util.ArrayList<>();
    /** Отложенные обработчики {@code LifecycleEvents.TAGS}. */
    private final java.util.List<Runnable> pendingTags = new java.util.ArrayList<>();

    void runLifecycleCommands(String owner, Object configuration, LifecycleEventHandler<?> handler) {
        // Paper запускает COMMANDS после onEnable всех плагинов; синхронный
        // запуск ломает state-machine Incendo Cloud (GrimAC): обработчик
        // вызывался прямо из registerEventHandler, лок регистрации
        // срабатывал раньше, чем Cloud выставит commandRegistrationHandler.
        pendingCommands.add(() -> dispatchCommands(owner, configuration, handler));
    }

    /** Выполняет отложенные COMMANDS-обработчики (конец включения плагинов). */
    void flushLifecycleCommands() {
        java.util.List<Runnable> queued = new java.util.ArrayList<>(this.pendingCommands);
        this.pendingCommands.clear();
        for (Runnable runnable : queued) {
            try {
                runnable.run();
            } catch (Throwable broken) {
                this.logger.log(Level.WARNING, "lifecycle: deferred command registration failed",
                        broken);
            }
        }
    }

    private void dispatchCommands(String owner, Object configuration,
            LifecycleEventHandler<?> handler) {
        LifecycleCommands registrar = new LifecycleCommands(this);
        PluginMeta meta = plugins.plugins.get(owner) != null
                ? plugins.plugins.get(owner).getPluginMeta()
                : null;
        registrar.ownedBy(meta);
        var event = new CommandsEvent(registrar);
        try {
            callHandler(handler, event);
            Bridge.log(3, "lifecycle[" + owner + "]: " + registrar.registered()
                    + " command(s) registered");
        } catch (Throwable t) {
            if (!Internals.report(logger, owner, "command registration", t)) {
                logger.log(Level.SEVERE, "lifecycle[" + owner + "]: command registration failed", t);
            }
        }
    }

    /** {@code DATAPACK_DISCOVERY}: теги паков плагина становятся видны {@code getTag}. */
    /** Явно печатает цепочку причин (log4j теряет причину ExceptionInInitializerError). */
    private void logCauseChain(String what, Throwable error) {
        int depth = 0;
        for (Throwable cause = error.getCause(); cause != null && depth++ < 12; cause = cause.getCause()) {
            logger.log(Level.SEVERE, what + ": caused by "
                    + cause.getClass().getName() + ": " + cause.getMessage(), cause);
        }
    }

    void runLifecycleDatapacks(String owner, LifecycleEventHandler<?> handler) {
        try {
            callHandler(handler, new Tags.DiscoveryEvent(new Tags.Registrar(owner)));
        } catch (Throwable t) {
            logger.log(Level.SEVERE, "lifecycle[" + owner + "]: datapack discovery failed", t);
            // ExceptionInInitializerError иногда теряет исходную причину в логгере;
            // печатаем цепочку явно, иначе нельзя понять, какой член NMS не найден.
            int depth = 0;
            for (Throwable cause = t.getCause(); cause != null && depth++ < 10; cause = cause.getCause()) {
                logger.log(Level.SEVERE, "lifecycle[" + owner + "]: caused by "
                        + cause.getClass().getName() + ": " + cause.getMessage(), cause);
            }
        }
    }

    /** {@code TAGS}: post/pre-flatten по реестру после загрузки тегов паков. */
    void runLifecycleTags(String owner, String phase, Object registry, LifecycleEventHandler<?> handler) {
        // Теги реестров, которые ядро читает из данных (чары, виды урона…),
        // нужны до загрузки реестров: такие обработчики идут в проход bootstrap.
        boolean early = bootstrapping && registry instanceof io.papermc.paper.registry.RegistryKey<?> key
                && RegistryEdit.EDITABLE.contains(key.key().value());
        (early ? earlyTags : pendingTags).add(() -> {
            try {
                callHandler(handler, Tags.event(phase, registry));
            } catch (Throwable t) {
                if (!Internals.report(logger, owner, "tag lifecycle", t)) {
                    logger.log(Level.SEVERE, "lifecycle[" + owner + "]: tag event failed", t);
                }
            }
        });
    }

    /** Идёт проход {@code bootstrap} до загрузки реестров ядром. */
    private boolean bootstrapping;
    private final java.util.List<Runnable> earlyTags = new java.util.ArrayList<>();
    /** Загрузчики, созданные проходом {@link #bootstrapRegistries}. */
    private Loaders prepared;

    private record Loaders(List<PluginLoader> loaders, List<PluginDescriptionFile> descriptions,
            List<File> jars, int count, int skipped) {}

    /**
     * Paper: {@code bootstrap} всех плагинов и {@code RegistryEvents} идут до
     * заморозки реестров. Плагины здесь не создаются — только загрузчики.
     * Результат — JSON записей и тегов либо {@code null}, если менять нечего.
     */
    String bootstrapRegistries(File dir, java.nio.file.Path dataRoot, java.nio.file.Path world) {
        bootstrapping = true;
        try {
            prepared = prepare(dir);
            if (prepared == null) {
                return null;
            }
            for (int i = 0; i < prepared.loaders().size(); i++) {
                PluginLoader loader = prepared.loaders().get(i);
                try {
                    loader.runPaperLoader(logger);
                    withoutBukkitServer(loader);
                } catch (Throwable t) {
                    // Та же ошибка повторится при создании плагина и снимет его.
                    logger.log(Level.SEVERE, "bootstrap of " + prepared.jars().get(i).getName() + " failed", t);
                }
            }
            earlyTags.forEach(Runnable::run);
            earlyTags.clear();
            RegistryEdit.Result result = RegistryEdit.run(dataRoot, Tags.packValues(RegistryEdit.EDITABLE));
            RegistryEdit.clear();
            try {
                result.packs = Tags.unpack(world.resolve(".chunkwake-plugin-packs"));
            } catch (java.io.IOException e) {
                logger.log(Level.SEVERE, "plugin datapacks", e);
            }
            return result.isEmpty() ? null : result.json();
        } finally {
            bootstrapping = false;
        }
    }

    private void withoutBukkitServer(PluginLoader loader) throws ReflectiveOperationException {
        java.lang.reflect.Field bukkitServer = org.bukkit.Bukkit.class.getDeclaredField("server");
        bukkitServer.setAccessible(true);
        Object saved = bukkitServer.get(null);
        try {
            bukkitServer.set(null, null);
            loader.runBootstrapper();
        } finally {
            bukkitServer.set(null, saved);
        }
    }

    /** Выполняет отложенные TAGS-обработчики после включения всех плагинов. */
    void flushLifecycleTags() {
        java.util.List<Runnable> queued = new java.util.ArrayList<>(this.pendingTags);
        this.pendingTags.clear();
        for (Runnable runnable : queued) {
            runnable.run();
        }
    }

    /** Теги блоков и предметов: ванильные из Rust плюс теги датапаков плагинов. */
    public <T extends org.bukkit.Keyed> org.bukkit.Tag<T> getTag(String registry, org.bukkit.NamespacedKey tag,
            Class<T> clazz) {
        return Tags.get(registry, tag, clazz);
    }

    /** {@code Server.getTags}: все теги реестра. */
    public <T extends org.bukkit.Keyed> Iterable<org.bukkit.Tag<T>> getTags(String registry, Class<T> clazz) {
        return Tags.all(registry, clazz);
    }

    /** {@code Server.getRegistry(Class)} (Skript/Paper API). */
    public <T extends org.bukkit.Keyed> org.bukkit.Registry<T> getRegistry(Class<T> type) {
        return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(type);
    }

    /** {@code Server.getRegistry(RegistryKey)} (Paper API). */
    public <T extends org.bukkit.Keyed> org.bukkit.Registry<T> getRegistry(
            io.papermc.paper.registry.RegistryKey<T> key) {
        return io.papermc.paper.registry.RegistryAccess.registryAccess().getRegistry(key);
    }

    /** Обработчик типизирован по событию, поэтому зовём через приведение. */
    @SuppressWarnings("unchecked")
    private static void callHandler(LifecycleEventHandler<?> handler, LifecycleEvent event) {
        ((LifecycleEventHandler<LifecycleEvent>) handler).run(event);
    }

    /** Событие с регистратором команд: единственное, что мы диспетчеризуем. */
    private static final class CommandsEvent implements ReloadableRegistrarEvent<Commands> {
        private final LifecycleCommands registrar;

        CommandsEvent(LifecycleCommands registrar) {
            this.registrar = registrar;
        }

        @Override
        public Commands registrar() {
            return registrar;
        }

        @Override
        public Cause cause() {
            return Cause.INITIAL;
        }
    }

    /**
     * Команда из lifecycle-регистратора: {@link LifecycleCommands} уже создал
     * brigadier-узел, здесь он становится командой нашего {@code CommandMap}.
     */
    void registerLifecycleCommand(String fallbackPrefix, String name,
            com.mojang.brigadier.tree.LiteralCommandNode<io.papermc.paper.command.brigadier.CommandSourceStack> node,
            PluginMeta owner) {
        String usage = node.getUsageText().isEmpty() ? "/" + name : node.getUsageText();
        var command = new LifecycleCommands.BrigadierCommand(name, "Registered by " + fallbackPrefix, usage, node,
                owner != null ? owner.getName() : fallbackPrefix);
        if (commands.register(fallbackPrefix, command)) {
            Bridge.log(3, "lifecycle: /" + name + " from " + fallbackPrefix);
        }
    }

    SimpleCommandMap commandMap() { return commands; }

    public boolean dispatchCommand(CommandSender sender, String line) {
        return commands.dispatch(sender, line);
    }

    public int broadcastMessage(String message) {
        return broadcast(legacy(message));
    }

    public int broadcast(Component message) {
        return PlayerEventTable.broadcast(this, message);
    }

    /** {@code FeedbackForwardingSender}: права консоли, ответы — плагину. */
    public CommandSender createCommandSender(java.util.function.Consumer<? super Component> feedback) {
        return Stub.of(CommandSender.class, new Forwarding(this, feedback));
    }

    static final class Forwarding extends Console {
        private final java.util.function.Consumer<? super Component> feedback;

        Forwarding(ChunkwakeServer server, java.util.function.Consumer<? super Component> feedback) {
            super(server);
            this.feedback = java.util.Objects.requireNonNull(feedback, "feedback");
        }

        @Override public String getName() { return "FeedbackForwardingSender"; }
        @Override public Component name() { return Component.text(getName()); }
        @Override public void sendMessage(String m) { sendMessage(legacy(m)); }
        @Override public void sendMessage(Component c) { feedback.accept(c); }
        public void setOp(boolean value) {
            throw new UnsupportedOperationException("Cannot change operator status of " + getName());
        }
    }

    /** Консоль: сообщения уходят в лог. */
    static class Console {
        private final ChunkwakeServer server;
        private final Spigot spigot = new Spigot();

        Console(ChunkwakeServer server) {
            this.server = server;
        }

        public String getName() { return "CONSOLE"; }
        public Server getServer() { return server.api; }
        public boolean isOp() { return true; }
        public boolean hasPermission(String p) { return true; }
        public boolean hasPermission(org.bukkit.permissions.Permission p) { return true; }
        public boolean isPermissionSet(String p) { return true; }
        public boolean isConversing() { return false; }
        public Component name() { return Component.text("CONSOLE"); }

        public void sendMessage(String m) {
            server.logger.info(m);
        }

        public void sendMessage(String... ms) {
            for (String m : ms) sendMessage(m);
        }

        public void sendMessage(Component c) {
            server.logger.info(plain(c));
        }

        /** {@code CommandSender.spigot()}: BlueMap и другие Spigot-плагины шлют BaseComponent. */
        public org.bukkit.command.CommandSender.Spigot spigot() {
            return spigot;
        }

        final class Spigot extends org.bukkit.command.CommandSender.Spigot {
            @Override
            public void sendMessage(net.md_5.bungee.api.chat.BaseComponent component) {
                if (component != null) {
                    Console.this.sendMessage(component.toPlainText());
                }
            }

            @Override
            public void sendMessage(net.md_5.bungee.api.chat.BaseComponent... components) {
                if (components != null) {
                    for (net.md_5.bungee.api.chat.BaseComponent component : components) {
                        sendMessage(component);
                    }
                }
            }
        }
    }

}
