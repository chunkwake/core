package net.minecraft.server;

import net.minecraft.server.network.ServerConnectionListener;

/**
 * Минимальный NMS-класс для ProtocolLib.
 *
 * <p>ProtocolLib ищет {@code net.minecraft.server.MinecraftServer} при
 * инициализации сетевого инжектора, берёт singleton и вызывает геттер
 * {@code ServerConnection}. Пока у сервера нет настоящего NMS, эти объекты
 * служат точкой опоры для рефлексии.
 */
public class MinecraftServer {
    public static final String VERSION = "26.4.1";
    public static final MinecraftServer SERVER = new net.minecraft.server.dedicated.DedicatedServer();

    public final ServerConnectionListener connection = new ServerConnectionListener();
    /** {@code MinecraftServer.vanillaCommandDispatcher} (CommandAPI). */
    public final net.minecraft.commands.Commands vanillaCommandDispatcher =
            new net.minecraft.commands.Commands();

    /** {@code MinecraftServer.storageSource} (Pl3xMap). */
    public final net.minecraft.world.level.storage.LevelStorageSource$LevelStorageAccess storageSource =
            new net.minecraft.world.level.storage.LevelStorageSource$LevelStorageAccess();

    /**
     * Поля, которые TabTPS ищет рефлексией: тип {@code TickData} и имя,
     * начинающееся с {@code tickTimes}. Нужно минимум три.
     */
    public static final ca.spottedleaf.common.time.TickData tickTimes5s =
            new ca.spottedleaf.common.time.TickData();
    public static final ca.spottedleaf.common.time.TickData tickTimes10s =
            new ca.spottedleaf.common.time.TickData();
    public static final ca.spottedleaf.common.time.TickData tickTimes1m =
            new ca.spottedleaf.common.time.TickData();

    private final ServerTickRateManager tickRateManager = new ServerTickRateManager();
    /** Поле, которое ищет CraftEngine (MinecraftServerProxy#getScoreboard). */
    private final net.minecraft.world.scores.Scoreboard scoreboard =
            new net.minecraft.world.scores.Scoreboard();

    /** Поле, которое ищет CraftEngine (getLootData). */
    private final net.minecraft.world.level.storage.loot.LootData lootData =
            new net.minecraft.world.level.storage.loot.LootData();

    /** {@code MinecraftServer.getRecipeManager()} (CraftEngine). */
    public net.minecraft.world.item.crafting.RecipeManager getRecipeManager() {
        return new net.minecraft.world.item.crafting.RecipeManager();
    }

    /** Поле, которое ищет CraftEngine (getStructureTemplateManager). */
    private final net.minecraft.world.level.levelgen.structure.StructureTemplateManager structureTemplateManager =
            new net.minecraft.world.level.levelgen.structure.StructureTemplateManager();

    /** {@code MinecraftServer.hasStopped()} (CraftEngine). */
    public boolean hasStopped() {
        return false;
    }

    /** {@code MinecraftServer.registries()} (CraftEngine). */
    public net.minecraft.core.RegistryAccess registries() {
        return net.minecraft.core.RegistryAccess.EMPTY;
    }

    public ServerTickRateManager tickRateManager() {
        return this.tickRateManager;
    }

    public static MinecraftServer getServer() {
        return SERVER;
    }

    /** Paper: {@code SharedConstants.getCurrentVersion().name()} = "26.4.1". */
    public String getServerVersion() {
        return VERSION;
    }

    public net.minecraft.server.network.ServerConnection getConnection() {
        return this.connection;
    }

    /** Тики Chunkwake идут в главном потоке сервера (Axiom, Paper API). */
    public boolean isSameThread() {
        return true;
    }

    public boolean isRunning() {
        return true;
    }

    public boolean isUnderSpawnProtection(net.minecraft.server.level.ServerLevel level,
            net.minecraft.core.BlockPos pos, net.minecraft.world.entity.player.Player player) {
        return false;
    }

    public net.minecraft.server.packs.repository.PackRepository getPackRepository() {
        return new net.minecraft.server.packs.repository.PackRepository();
    }

    /** {@code MinecraftServer.getWorldData()} (CommandAPI). */
    public net.minecraft.world.level.storage.WorldData getWorldData() {
        return net.minecraft.world.level.storage.WorldData.create();
    }

    /** {@code MinecraftServer.getCommands()} (CommandAPI). */
    public net.minecraft.commands.Commands getCommands() {
        return this.vanillaCommandDispatcher;
    }

    public net.minecraft.server.ReloadableServerRegistries reloadableRegistries() {
        return null;
    }

    /** Ключи измерений (Axiom обходит их каждый тик). */
    public java.util.Set<net.minecraft.resources.ResourceKey<net.minecraft.world.level.Level>> levelKeys() {
        return java.util.Set.of();
    }

    public net.minecraft.server.level.ServerLevel getLevel(
            net.minecraft.resources.ResourceKey<net.minecraft.world.level.Level> key) {
        for (org.bukkit.World world : org.bukkit.Bukkit.getWorlds()) {
            if (world.getKey().toString().equals(key.location().toString())
                    && world instanceof org.bukkit.craftbukkit.CraftWorld craft) {
                return craft.getHandle();
            }
        }
        return null;
    }

    /** Все измерения (Axiom обходит их каждый тик). */
    public Iterable<net.minecraft.server.level.ServerLevel> getAllLevels() {
        return java.util.List.of();
    }

    public int getTickCount() {
        return 0;
    }

    /** {@code MinecraftServer.registryAccess()}: реестры для команд/плагинов. */
    public net.minecraft.core.RegistryAccess.Frozen registryAccess() {
        return net.minecraft.core.RegistryAccess.Frozen.empty();
    }

    public void execute(Runnable runnable) {
        runnable.run();
    }

    public net.minecraft.world.level.storage.LevelData.RespawnData getRespawnData() {
        return net.minecraft.world.level.storage.LevelData.RespawnData.DEFAULT;
    }

    public java.nio.file.Path getWorldPath(
            net.minecraft.world.level.storage.LevelResource resource) {
        java.nio.file.Path root = java.nio.file.Path.of(
                System.getProperty("user.dir", ".")).resolve("world");
        if (resource == null || resource.getName().isEmpty()) {
            return root;
        }
        return root.resolve(resource.getName());
    }

    private final net.minecraft.server.players.PlayerList playerList =
            new net.minecraft.server.players.PlayerList();

    public net.minecraft.server.players.PlayerList getPlayerList() {
        return this.playerList;
    }

    private net.minecraft.world.level.storage.SavedDataStorage dataStorage;

    /** Данные плагинов, общие для сервера: {@code world/data}. */
    public synchronized net.minecraft.world.level.storage.SavedDataStorage getDataStorage() {
        if (this.dataStorage == null) {
            this.dataStorage = new net.minecraft.world.level.storage.SavedDataStorage(
                    this.getWorldPath(net.minecraft.world.level.storage.LevelResource.DATA));
        }
        return this.dataStorage;
    }

    /** Дописывает на диск то, что плагины изменили в {@link #getDataStorage()}. */
    public synchronized java.util.concurrent.CompletableFuture<?> savePluginData() {
        return this.dataStorage == null ? java.util.concurrent.CompletableFuture.completedFuture(null)
                : this.dataStorage.scheduleSave();
    }

    public java.nio.file.Path getServerDirectory() {
        return java.nio.file.Path.of("");
    }

    public boolean isDedicatedServer() {
        return true;
    }

    public boolean isSingleplayer() {
        return false;
    }

    public com.mojang.authlib.GameProfile getSingleplayerProfile() {
        return null;
    }

    public net.minecraft.server.permissions.LevelBasedPermissionSet getProfilePermissions(
            net.minecraft.server.players.NameAndId user) {
        return this.getPlayerList().isOp(user) ? net.minecraft.server.permissions.LevelBasedPermissionSet.OWNER
                : net.minecraft.server.permissions.LevelBasedPermissionSet.ALL;
    }

    public Services services() {
        return new Services(dev.chunkwake.bridge.NameCache.INSTANCE);
    }
}
