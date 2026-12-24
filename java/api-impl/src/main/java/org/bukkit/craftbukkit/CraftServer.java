package org.bukkit.craftbukkit;

import dev.chunkwake.bridge.PlayerCalls;

/**
 * Настоящий класс сервера (как {@code CraftServer} в CraftBukkit).
 *
 * <p>Нужен плагинам, которые определяют пакет CraftBukkit по
 * {@code Bukkit.getServer().getClass().getPackage()} (ProtocolLib:
 * {@code MinecraftReflection.getCraftBukkitPackage()} и
 * {@code getCraftBukkitClass("CraftServer")}). Все методы {@code Server}
 * делегируются в {@code ChunkwakeServer} через {@link PlayerCalls}.
 */
public class CraftServer implements org.bukkit.Server {
    private final Object handle;
    /** Прямые вызовы в {@code handle}. */
    private final org.bukkit.Server api;
    /**
     * `SimpleCommandMap` реального сервера. Lamp/revxrsal (FancyHolograms и др.)
     * достаёт это поле рефлексией из `Bukkit.getServer().getClass()`
     * (`getDeclaredField("commandMap")`), как в CraftBukkit.
     *
     * <p>Поле заполняется не в конструкторе: `ChunkwakeServer` создаёт этот
     * объект до инициализации собственного `commands`, поэтому карта
     * привязывается снаружи через {@link #bindCommandMap}.
     */
    private volatile org.bukkit.command.CommandMap commandMap;
    /**
     * Алиас для CraftEngine (CraftServerProxy): getPlayerList() читает
     * поле playerList.
     */
    public final net.minecraft.server.players.PlayerList playerList;

    private final net.minecraft.server.dedicated.DedicatedPlayerList nmsHandle =
            new net.minecraft.server.dedicated.DedicatedPlayerList();
    private final net.minecraft.server.dedicated.DedicatedServer nmsServer =
            net.minecraft.server.dedicated.DedicatedServer.create();

    public CraftServer(Object handle) {
        this.handle = handle;
        this.api = PlayerCalls.bind(handle, this);
        this.playerList = this.nmsHandle;
    }

    /** Привязка карты команд (см. {@link #commandMap}). */
    public void bindCommandMap(org.bukkit.command.CommandMap map) {
        this.commandMap = map;
    }


    public net.minecraft.server.dedicated.DedicatedPlayerList getHandle() {
        return this.nmsHandle;
    }

    @Override public java.lang.String getName() {
        return this.api.getName();
    }

    @Override public void shutdown() {
        this.api.shutdown();
    }

    @Override public org.bukkit.UnsafeValues getUnsafe() {
        return this.api.getUnsafe();
    }

    @Override public java.util.logging.Logger getLogger() {
        return this.api.getLogger();
    }

    @Override public int getPort() {
        return this.api.getPort();
    }

    @Override public org.bukkit.map.MapView getMap(int p0) {
        return this.api.getMap(p0);
    }

    @Override public org.bukkit.map.MapView createMap(org.bukkit.World p0) {
        return this.api.createMap(p0);
    }

    @Override public void broadcast(net.md_5.bungee.api.chat.BaseComponent p0) {
        this.api.broadcast(p0);
    }

    @Override public int broadcast(java.lang.String p0, java.lang.String p1) {
        return this.api.broadcast(p0, p1);
    }

    @Override public void broadcast(net.md_5.bungee.api.chat.BaseComponent[] p0) {
        this.api.broadcast(p0);
    }

    @Override public int broadcast(net.kyori.adventure.text.Component p0, java.lang.String p1) {
        return this.api.broadcast(p0, p1);
    }

    @Override public int broadcast(net.kyori.adventure.text.Component p0) {
        return this.api.broadcast(p0);
    }

    /**
     * Paper {@code CraftServer.syncCommands()}: пересобрать Brigadier-дерево
     * после регистрации/снятия команд (PlugManX и др.). Команды у нас
     * диспетчеризуются из Rust, поэтому достаточно уведомить Java-сторону.
     */
    public void syncCommands() {
        PlayerCalls.extra(this.handle, "syncCommands");
    }

    @Override public void reload() {
        this.api.reload();
    }

    @Override public java.lang.String getVersion() {
        return this.api.getVersion();
    }

    @Override public void sendPlainMessage(java.lang.String p0) {
        this.api.sendPlainMessage(p0);
    }

    @Override public java.lang.String getBukkitVersion() {
        return this.api.getBukkitVersion();
    }

    @Override public org.bukkit.inventory.ItemStack createExplorerMap(org.bukkit.World p0, org.bukkit.Location p1, org.bukkit.StructureType p2) {
        return this.api.createExplorerMap(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.ItemStack createExplorerMap(org.bukkit.World p0, org.bukkit.Location p1, org.bukkit.generator.structure.StructureType p2, org.bukkit.map.MapCursor.Type p3, int p4, boolean p5) {
        return this.api.createExplorerMap(p0, p1, p2, p3, p4, p5);
    }

    @Override public org.bukkit.inventory.ItemStack createExplorerMap(org.bukkit.World p0, org.bukkit.Location p1, org.bukkit.generator.structure.StructureType p2, org.bukkit.map.MapCursor.Type p3) {
        return this.api.createExplorerMap(p0, p1, p2, p3);
    }

    @Override public org.bukkit.inventory.ItemStack createExplorerMap(org.bukkit.World p0, org.bukkit.Location p1, org.bukkit.StructureType p2, int p3, boolean p4) {
        return this.api.createExplorerMap(p0, p1, p2, p3, p4);
    }

    @Override public int getTicksPerSpawns(org.bukkit.entity.SpawnCategory p0) {
        return this.api.getTicksPerSpawns(p0);
    }

    @Override public int getSpawnLimit(org.bukkit.entity.SpawnCategory p0) {
        return this.api.getSpawnLimit(p0);
    }

    @Override public int getMaxPlayers() {
        return this.api.getMaxPlayers();
    }

    @Override public boolean removeRecipe(org.bukkit.NamespacedKey p0) {
        return this.api.removeRecipe(p0);
    }

    @Override public boolean removeRecipe(org.bukkit.NamespacedKey p0, boolean p1) {
        return this.api.removeRecipe(p0, p1);
    }

    @Override public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] p0, org.bukkit.World p1, org.bukkit.entity.Player p2) {
        return this.api.craftItemResult(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.ItemCraftResult craftItemResult(org.bukkit.inventory.ItemStack[] p0, org.bukkit.World p1) {
        return this.api.craftItemResult(p0, p1);
    }

    @Override public java.io.File getPluginsFolder() {
        return this.api.getPluginsFolder();
    }

    @Override public java.util.Collection getOnlinePlayers() {
        return this.api.getOnlinePlayers();
    }

    @Override public void setMaxPlayers(int p0) {
        this.api.setMaxPlayers(p0);
    }

    @Override public int getViewDistance() {
        return this.api.getViewDistance();
    }

    @Override public int getSimulationDistance() {
        return this.api.getSimulationDistance();
    }

    @Override public java.lang.String getWorldType() {
        return this.api.getWorldType();
    }

    @Override public java.lang.String getMinecraftVersion() {
        return this.api.getMinecraftVersion();
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.block.Block p0) {
        return this.api.isOwnedByCurrentRegion(p0);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.World p0, int p1, int p2, int p3) {
        return this.api.isOwnedByCurrentRegion(p0, p1, p2, p3);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.World p0, int p1, int p2, int p3, int p4) {
        return this.api.isOwnedByCurrentRegion(p0, p1, p2, p3, p4);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.World p0, io.papermc.paper.math.Position p1, int p2) {
        return this.api.isOwnedByCurrentRegion(p0, p1, p2);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.Location p0) {
        return this.api.isOwnedByCurrentRegion(p0);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.World p0, io.papermc.paper.math.Position p1) {
        return this.api.isOwnedByCurrentRegion(p0, p1);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.Location p0, int p1) {
        return this.api.isOwnedByCurrentRegion(p0, p1);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.World p0, int p1, int p2) {
        return this.api.isOwnedByCurrentRegion(p0, p1, p2);
    }

    @Override public boolean isOwnedByCurrentRegion(org.bukkit.entity.Entity p0) {
        return this.api.isOwnedByCurrentRegion(p0);
    }

    @Override public boolean getGenerateStructures() {
        return this.api.getGenerateStructures();
    }

    @Override public int getMaxWorldSize() {
        return this.api.getMaxWorldSize();
    }

    @Override public boolean getAllowEnd() {
        return this.api.getAllowEnd();
    }

    @Override public boolean getAllowNether() {
        return this.api.getAllowNether();
    }

    @Override public int broadcastMessage(java.lang.String p0) {
        return this.api.broadcastMessage(p0);
    }

    @Override public void sendRichMessage(java.lang.String p0) {
        this.api.sendRichMessage(p0);
    }

    @Override public void sendRichMessage(java.lang.String p0, net.kyori.adventure.text.minimessage.tag.resolver.TagResolver[] p1) {
        this.api.sendRichMessage(p0, p1);
    }

    @Override public java.lang.String getResourcePackHash() {
        return this.api.getResourcePackHash();
    }

    @Override public org.bukkit.packs.ResourcePack getServerResourcePack() {
        return this.api.getServerResourcePack();
    }

    @Override public java.lang.String getResourcePack() {
        return this.api.getResourcePack();
    }

    @Override public boolean isLoggingIPs() {
        return this.api.isLoggingIPs();
    }

    @Override public java.util.List getInitialDisabledPacks() {
        return this.api.getInitialDisabledPacks();
    }

    @Override public org.bukkit.ServerTickManager getServerTickManager() {
        return this.api.getServerTickManager();
    }

    @Override public java.lang.String getResourcePackPrompt() {
        return this.api.getResourcePackPrompt();
    }

    @Override public void setWhitelist(boolean p0) {
        this.api.setWhitelist(p0);
    }

    @Override public boolean isWhitelistEnforced() {
        return this.api.isWhitelistEnforced();
    }

    @Override public void setWhitelistEnforced(boolean p0) {
        this.api.setWhitelistEnforced(p0);
    }

    @Override public boolean isResourcePackRequired() {
        return this.api.isResourcePackRequired();
    }

    @Override public boolean hasWhitelist() {
        return this.api.hasWhitelist();
    }

    @Override public java.util.Set getWhitelistedPlayers() {
        return this.api.getWhitelistedPlayers();
    }

    @Override public void reloadWhitelist() {
        this.api.reloadWhitelist();
    }

    @Override public java.util.List getInitialEnabledPacks() {
        return this.api.getInitialEnabledPacks();
    }

    @Override public int getMaxChainedNeighborUpdates() {
        return this.api.getMaxChainedNeighborUpdates();
    }

    @Override public int getTicksPerWaterUndergroundCreatureSpawns() {
        return this.api.getTicksPerWaterUndergroundCreatureSpawns();
    }

    @Override public boolean suggestPlayerNamesWhenNullTabCompletions() {
        return this.api.suggestPlayerNamesWhenNullTabCompletions();
    }

    @Override public int getWaterUndergroundCreatureSpawnLimit() {
        return this.api.getWaterUndergroundCreatureSpawnLimit();
    }

    @Override public int getTicksPerWaterAmbientSpawns() {
        return this.api.getTicksPerWaterAmbientSpawns();
    }

    @Override public org.bukkit.Server.Spigot spigot() {
        return this.api.spigot();
    }

    @Override public java.util.List getWorlds() {
        return this.api.getWorlds();
    }

    @Override public void reloadData() {
        this.api.reloadData();
    }

    @Override public java.lang.String getIp() {
        return this.api.getIp();
    }

    @Override public org.bukkit.World getWorld(org.bukkit.NamespacedKey p0) {
        return this.api.getWorld(p0);
    }

    @Override public org.bukkit.World getWorld(java.util.UUID p0) {
        return this.api.getWorld(p0);
    }

    @Override public org.bukkit.World getWorld(net.kyori.adventure.key.Key p0) {
        return this.api.getWorld(p0);
    }

    @Override public org.bukkit.World getWorld(java.lang.String p0) {
        return this.api.getWorld(p0);
    }

    @Override public org.bukkit.entity.Player getPlayer(java.util.UUID p0) {
        return this.api.getPlayer(p0);
    }

    @Override public org.bukkit.entity.Player getPlayer(java.lang.String p0) {
        return this.api.getPlayer(p0);
    }

    @Override public boolean addRecipe(org.bukkit.inventory.Recipe p0, boolean p1) {
        return this.api.addRecipe(p0, p1);
    }

    @Override public boolean addRecipe(org.bukkit.inventory.Recipe p0) {
        return this.api.addRecipe(p0);
    }

    @Override public void motd(net.kyori.adventure.text.Component p0) {
        this.api.motd(p0);
    }

    @Override public net.kyori.adventure.text.Component motd() {
        return this.api.motd();
    }

    @Override public double[] getTPS() {
        return this.api.getTPS();
    }

    @Override public boolean isHardcore() {
        return this.api.isHardcore();
    }

    @Override public void banIP(java.net.InetAddress p0) {
        this.api.banIP(p0);
    }

    @Override public void banIP(java.lang.String p0) {
        this.api.banIP(p0);
    }

    @Override public java.lang.String getMotd() {
        return this.api.getMotd();
    }

    @Override public void setMotd(java.lang.String p0) {
        this.api.setMotd(p0);
    }

    @Override public void unbanIP(java.net.InetAddress p0) {
        this.api.unbanIP(p0);
    }

    @Override public void unbanIP(java.lang.String p0) {
        this.api.unbanIP(p0);
    }

    @Override public org.bukkit.BanList getBanList(org.bukkit.BanList.Type p0) {
        return this.api.getBanList(p0);
    }

    @Override public org.bukkit.BanList getBanList(io.papermc.paper.ban.BanListType p0) {
        return this.api.getBanList(p0);
    }

    @Override public void restart() {
        this.api.restart();
    }

    @Override public java.util.Set getIPBans() {
        return this.api.getIPBans();
    }

    @Override public boolean isPaused() {
        return this.api.isPaused();
    }

    @Override public org.bukkit.help.HelpMap getHelpMap() {
        return this.api.getHelpMap();
    }

    @Override public org.bukkit.entity.Entity getEntity(java.util.UUID p0) {
        return this.api.getEntity(p0);
    }

    @Override public org.bukkit.inventory.ItemStack craftItem(org.bukkit.inventory.ItemStack[] p0, org.bukkit.World p1) {
        return this.api.craftItem(p0, p1);
    }

    @Override public org.bukkit.inventory.ItemStack craftItem(org.bukkit.inventory.ItemStack[] p0, org.bukkit.World p1, org.bukkit.entity.Player p2) {
        return this.api.craftItem(p0, p1, p2);
    }

    @Override public java.lang.Iterable getTags(java.lang.String p0, java.lang.Class p1) {
        return this.api.getTags(p0, p1);
    }

    @Override public org.bukkit.Tag getTag(java.lang.String p0, org.bukkit.NamespacedKey p1, java.lang.Class p2) {
        return this.api.getTag(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.Recipe getRecipe(org.bukkit.NamespacedKey p0) {
        return this.api.getRecipe(p0);
    }

    @Override public boolean isStopping() {
        return this.api.isStopping();
    }

    @Override public boolean hasRecipe(org.bukkit.NamespacedKey p0) {
        return this.api.hasRecipe(p0);
    }

    @Override public org.bukkit.boss.KeyedBossBar getBossBar(org.bukkit.NamespacedKey p0) {
        return this.api.getBossBar(p0);
    }

    @Override public boolean addRecipes(java.lang.Iterable p0) {
        return this.api.addRecipes(p0);
    }

    @Override public boolean isAcceptingTransfers() {
        return this.api.isAcceptingTransfers();
    }

    @Override public boolean getAllowFlight() {
        return this.api.getAllowFlight();
    }

    @Override public boolean unloadWorld(java.lang.String p0, boolean p1) {
        return this.api.unloadWorld(p0, p1);
    }

    @Override public boolean unloadWorld(org.bukkit.World p0, boolean p1) {
        return this.api.unloadWorld(p0, p1);
    }

    @Override public java.util.Set getOperators() {
        return this.api.getOperators();
    }

    @Override public java.util.UUID getPlayerUniqueId(java.lang.String p0) {
        return this.api.getPlayerUniqueId(p0);
    }

    @Override public int getTicksPerMonsterSpawns() {
        return this.api.getTicksPerMonsterSpawns();
    }

    @Override public void setRespawnWorld(org.bukkit.World p0) {
        this.api.setRespawnWorld(p0);
    }

    @Override public java.util.List getRecipesFor(org.bukkit.inventory.ItemStack p0) {
        return this.api.getRecipesFor(p0);
    }

    @Override public boolean getOnlineMode() {
        return this.api.getOnlineMode();
    }

    @Override public void clearRecipes() {
        this.api.clearRecipes();
    }

    @Override public io.papermc.paper.configuration.ServerConfiguration getServerConfig() {
        return this.api.getServerConfig();
    }

    @Override public org.bukkit.GameMode getDefaultGameMode() {
        return this.api.getDefaultGameMode();
    }

    @Override public void setDefaultGameMode(org.bukkit.GameMode p0) {
        this.api.setDefaultGameMode(p0);
    }

    @Override public org.bukkit.plugin.ServicesManager getServicesManager() {
        return this.api.getServicesManager();
    }

    @Override public org.bukkit.OfflinePlayer getOfflinePlayerIfCached(java.lang.String p0) {
        return this.api.getOfflinePlayerIfCached(p0);
    }

    @Override public java.util.List matchPlayer(java.lang.String p0) {
        return this.api.matchPlayer(p0);
    }

    @Override public void updateResources() {
        this.api.updateResources();
    }

    @Override public void resetRecipes() {
        this.api.resetRecipes();
    }

    @Override public org.bukkit.World getRespawnWorld() {
        return this.api.getRespawnWorld();
    }

    @Override public void updateRecipes() {
        this.api.updateRecipes();
    }

    @Override public org.bukkit.World createWorld(org.bukkit.WorldCreator p0) {
        return this.api.createWorld(p0);
    }

    @Override public org.bukkit.entity.Player getPlayerExact(java.lang.String p0) {
        return this.api.getPlayerExact(p0);
    }

    @Override public boolean dispatchCommand(org.bukkit.command.CommandSender p0, java.lang.String p1) {
        return this.api.dispatchCommand(p0, p1);
    }

    @Override public long getConnectionThrottle() {
        return this.api.getConnectionThrottle();
    }

    @Override public boolean shouldSendChatPreviews() {
        return this.api.shouldSendChatPreviews();
    }

    @Override public org.bukkit.WorldBorder createWorldBorder() {
        return this.api.createWorldBorder();
    }

    /** Папка обновлений плагинов: {@code plugins/update}. */
    @Override public java.io.File getUpdateFolderFile() {
        java.io.File plugins = getPluginsFolder();
        return new java.io.File(plugins != null ? plugins : new java.io.File("plugins"), getUpdateFolder());
    }

    @Override public int getTicksPerWaterSpawns() {
        return this.api.getTicksPerWaterSpawns();
    }

    @Override public void savePlayers() {
        this.api.savePlayers();
    }

    @Override public org.bukkit.command.PluginCommand getPluginCommand(java.lang.String p0) {
        return this.api.getPluginCommand(p0);
    }

    @Override public org.bukkit.inventory.Recipe getCraftingRecipe(org.bukkit.inventory.ItemStack[] p0, org.bukkit.World p1) {
        return this.api.getCraftingRecipe(p0, p1);
    }

    @Override public java.util.Map getCommandAliases() {
        return this.api.getCommandAliases();
    }

    @Override public void setSpawnRadius(int p0) {
        this.api.setSpawnRadius(p0);
    }

    @Override public boolean isEnforcingSecureProfiles() {
        return this.api.isEnforcingSecureProfiles();
    }

    @Override public int getTicksPerAnimalSpawns() {
        return this.api.getTicksPerAnimalSpawns();
    }

    @Override public int getTicksPerAmbientSpawns() {
        return this.api.getTicksPerAmbientSpawns();
    }

    @Override public boolean isTickingWorlds() {
        return this.api.isTickingWorlds();
    }

    @Override public boolean getHideOnlinePlayers() {
        return this.api.getHideOnlinePlayers();
    }

    @Override public org.bukkit.scheduler.BukkitScheduler getScheduler() {
        return this.api.getScheduler();
    }

    @Override public org.bukkit.OfflinePlayer getOfflinePlayer(java.util.UUID p0) {
        return this.api.getOfflinePlayer(p0);
    }

    @Override public org.bukkit.OfflinePlayer getOfflinePlayer(java.lang.String p0) {
        return this.api.getOfflinePlayer(p0);
    }

    @Override public org.bukkit.profile.PlayerProfile createPlayerProfile(java.lang.String p0) {
        return this.api.createPlayerProfile(p0);
    }

    @Override public org.bukkit.profile.PlayerProfile createPlayerProfile(java.util.UUID p0) {
        return this.api.createPlayerProfile(p0);
    }

    @Override public org.bukkit.profile.PlayerProfile createPlayerProfile(java.util.UUID p0, java.lang.String p1) {
        return this.api.createPlayerProfile(p0, p1);
    }

    @Override public java.util.Set getBannedPlayers() {
        return this.api.getBannedPlayers();
    }

    @Override public java.util.Iterator recipeIterator() {
        return this.api.recipeIterator();
    }

    /** Имя папки обновлений (в CraftBukkit — {@code update}). */
    @Override public java.lang.String getUpdateFolder() {
        return "update";
    }

    @Override public boolean removeRecipes(java.lang.Iterable p0) {
        return this.api.removeRecipes(p0);
    }

    @Override public int getSpawnRadius() {
        return this.api.getSpawnRadius();
    }

    @Override public org.bukkit.plugin.PluginManager getPluginManager() {
        return this.api.getPluginManager();
    }

    @Override public org.bukkit.potion.PotionBrewer getPotionBrewer() {
        return this.api.getPotionBrewer();
    }

    @Override public net.kyori.adventure.text.Component shutdownMessage() {
        return this.api.shutdownMessage();
    }

    @Override public java.util.Iterator advancementIterator() {
        return this.api.advancementIterator();
    }

    @Override public java.util.List selectEntities(org.bukkit.command.CommandSender p0, java.lang.String p1) {
        return this.api.selectEntities(p0, p1);
    }

    @Override public org.bukkit.inventory.Merchant createMerchant() {
        return this.api.createMerchant();
    }

    @Override public org.bukkit.inventory.Merchant createMerchant(net.kyori.adventure.text.Component p0) {
        return this.api.createMerchant(p0);
    }

    @Override public org.bukkit.inventory.Merchant createMerchant(java.lang.String p0) {
        return this.api.createMerchant(p0);
    }

    @Override public int getWaterAnimalSpawnLimit() {
        return this.api.getWaterAnimalSpawnLimit();
    }

    @Override public com.destroystokyo.paper.profile.PlayerProfile createProfileExact(java.util.UUID p0, java.lang.String p1) {
        return this.api.createProfileExact(p0, p1);
    }

    @Override public java.io.File getWorldContainer() {
        return this.api.getWorldContainer();
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, int p1, java.lang.String p2) {
        return this.api.createInventory(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, org.bukkit.event.inventory.InventoryType p1, java.lang.String p2) {
        return this.api.createInventory(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, int p1, net.kyori.adventure.text.Component p2) {
        return this.api.createInventory(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, org.bukkit.event.inventory.InventoryType p1, net.kyori.adventure.text.Component p2) {
        return this.api.createInventory(p0, p1, p2);
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, int p1) {
        return this.api.createInventory(p0, p1);
    }

    @Override public org.bukkit.inventory.Inventory createInventory(org.bukkit.inventory.InventoryHolder p0, org.bukkit.event.inventory.InventoryType p1) {
        return this.api.createInventory(p0, p1);
    }

    @Override public org.bukkit.scoreboard.ScoreboardManager getScoreboardManager() {
        return this.api.getScoreboardManager();
    }

    @Override public long[] getTickTimes() {
        return this.api.getTickTimes();
    }

    @Override public org.bukkit.Registry getRegistry(java.lang.Class p0) {
        return this.api.getRegistry(p0);
    }

    @Override public java.lang.String getPermissionMessage() {
        return this.api.getPermissionMessage();
    }

    @Override public org.bukkit.inventory.ItemFactory getItemFactory() {
        return this.api.getItemFactory();
    }

    @Override public io.papermc.paper.datapack.DatapackManager getDatapackManager() {
        return this.api.getDatapackManager();
    }

    @Override public int getWaterAmbientSpawnLimit() {
        return this.api.getWaterAmbientSpawnLimit();
    }

    @Override public org.bukkit.util.CachedServerIcon loadServerIcon(java.awt.image.BufferedImage p0) throws Exception {
        return this.api.loadServerIcon(p0);
    }

    @Override public org.bukkit.util.CachedServerIcon loadServerIcon(java.io.File p0) throws Exception {
        return this.api.loadServerIcon(p0);
    }

    @Override public org.bukkit.ServerLinks getServerLinks() {
        return this.api.getServerLinks();
    }

    @Override public org.bukkit.block.data.BlockData createBlockData(java.lang.String p0) {
        return this.api.createBlockData(p0);
    }

    @Override public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material p0) {
        return this.api.createBlockData(p0);
    }

    @Override public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material p0, java.util.function.Consumer p1) {
        return this.api.createBlockData(p0, p1);
    }

    @Override public org.bukkit.block.data.BlockData createBlockData(org.bukkit.Material p0, java.lang.String p1) {
        return this.api.createBlockData(p0, p1);
    }

    @Override public java.lang.String getShutdownMessage() {
        return this.api.getShutdownMessage();
    }

    @Override public org.bukkit.Warning.WarningState getWarningState() {
        return this.api.getWarningState();
    }

    @Override public int getMonsterSpawnLimit() {
        return this.api.getMonsterSpawnLimit();
    }

    @Override public boolean forcesDefaultGameMode() {
        return this.api.forcesDefaultGameMode();
    }

    @Override public org.bukkit.plugin.messaging.Messenger getMessenger() {
        return this.api.getMessenger();
    }

    @Override public boolean isPrimaryThread() {
        return this.api.isPrimaryThread();
    }

    @Override public org.bukkit.util.CachedServerIcon getServerIcon() {
        return this.api.getServerIcon();
    }

    @Override public void setIdleTimeout(int p0) {
        this.api.setIdleTimeout(p0);
    }

    @Override public int getPauseWhenEmptyTime() {
        return this.api.getPauseWhenEmptyTime();
    }

    @Override public java.nio.file.Path getLevelDirectory() {
        return this.api.getLevelDirectory();
    }

    @Override public org.bukkit.OfflinePlayer[] getOfflinePlayers() {
        return this.api.getOfflinePlayers();
    }

    @Override public int getIdleTimeout() {
        return this.api.getIdleTimeout();
    }

    @Override public org.bukkit.generator.ChunkGenerator.ChunkData createChunkData(org.bukkit.World p0) {
        return this.api.createChunkData(p0);
    }

    @Override public org.bukkit.boss.BossBar createBossBar(java.lang.String p0, org.bukkit.boss.BarColor p1, org.bukkit.boss.BarStyle p2, org.bukkit.boss.BarFlag[] p3) {
        return this.api.createBossBar(p0, p1, p2, p3);
    }

    @Override public org.bukkit.boss.KeyedBossBar createBossBar(org.bukkit.NamespacedKey p0, java.lang.String p1, org.bukkit.boss.BarColor p2, org.bukkit.boss.BarStyle p3, org.bukkit.boss.BarFlag[] p4) {
        return this.api.createBossBar(p0, p1, p2, p3, p4);
    }

    @Override public boolean removeBossBar(org.bukkit.NamespacedKey p0) {
        return this.api.removeBossBar(p0);
    }

    @Override public org.bukkit.command.ConsoleCommandSender getConsoleSender() {
        return this.api.getConsoleSender();
    }

    @Override public double getAverageTickTime() {
        return this.api.getAverageTickTime();
    }

    @Override public java.util.Iterator getBossBars() {
        return this.api.getBossBars();
    }

    @Override public org.bukkit.structure.StructureManager getStructureManager() {
        return this.api.getStructureManager();
    }

    @Override public void reloadPermissions() {
        this.api.reloadPermissions();
    }

    @Override public boolean reloadCommandAliases() {
        return this.api.reloadCommandAliases();
    }

    @Override public void setPauseWhenEmptyTime(int p0) {
        this.api.setPauseWhenEmptyTime(p0);
    }

    @Override public int getAmbientSpawnLimit() {
        return this.api.getAmbientSpawnLimit();
    }

    @Override public org.bukkit.scoreboard.Criteria getScoreboardCriteria(java.lang.String p0) {
        return this.api.getScoreboardCriteria(p0);
    }

    @Override public net.kyori.adventure.text.Component permissionMessage() {
        return this.api.permissionMessage();
    }

    @Override public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.lang.String p0) {
        return this.api.createProfile(p0);
    }

    @Override public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID p0, java.lang.String p1) {
        return this.api.createProfile(p0, p1);
    }

    @Override public com.destroystokyo.paper.profile.PlayerProfile createProfile(java.util.UUID p0) {
        return this.api.createProfile(p0);
    }

    @Override public org.bukkit.advancement.Advancement getAdvancement(org.bukkit.NamespacedKey p0) {
        return this.api.getAdvancement(p0);
    }

    @Override public org.bukkit.loot.LootTable getLootTable(org.bukkit.NamespacedKey p0) {
        return this.api.getLootTable(p0);
    }

    @Override public int getCurrentTick() {
        return this.api.getCurrentTick();
    }

    @Override public org.bukkit.command.CommandSender createCommandSender(java.util.function.Consumer p0) {
        return this.api.createCommandSender(p0);
    }

    @Override public int getAnimalSpawnLimit() {
        return this.api.getAnimalSpawnLimit();
    }

    @Override public com.destroystokyo.paper.entity.ai.MobGoals getMobGoals() {
        return this.api.getMobGoals();
    }

    @Override public io.papermc.paper.threadedregions.scheduler.RegionScheduler getRegionScheduler() {
        return this.api.getRegionScheduler();
    }

    @Override public io.papermc.paper.threadedregions.scheduler.AsyncScheduler getAsyncScheduler() {
        return this.api.getAsyncScheduler();
    }

    @Override public org.bukkit.entity.EntityFactory getEntityFactory() {
        return this.api.getEntityFactory();
    }

    @Override public org.bukkit.command.SimpleCommandMap getCommandMap() {
        return (org.bukkit.command.SimpleCommandMap) this.api.getCommandMap();
    }

    @Override public io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler getGlobalRegionScheduler() {
        return this.api.getGlobalRegionScheduler();
    }

    @Override public boolean isGlobalTickThread() {
        return this.api.isGlobalTickThread();
    }

    @Override public void allowPausing(org.bukkit.plugin.Plugin p0, boolean p1) {
        this.api.allowPausing(p0, p1);
    }

    @Override public void sendPluginMessage(org.bukkit.plugin.Plugin p0, java.lang.String p1, byte[] p2) {
        this.api.sendPluginMessage(p0, p1, p2);
    }

    @Override public java.util.Set getListeningPluginChannels() {
        return this.api.getListeningPluginChannels();
    }

    @Override public void sendMessage(net.kyori.adventure.text.Component p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api.sendMessage(p0, p1);
    }

    @Override public void sendMessage(net.kyori.adventure.text.Component p0) {
        this.api.sendMessage(p0);
    }

    @Override public void sendMessage(net.kyori.adventure.chat.SignedMessage p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api.sendMessage(p0, p1);
    }

    @Override public java.lang.Iterable audiences() {
        return this.api.audiences();
    }

    @Override public void resetTitle() {
        this.api.resetTitle();
    }

    @Override public void openBook(net.kyori.adventure.inventory.Book p0) {
        this.api.openBook(p0);
    }

    @Override public void clearTitle() {
        this.api.clearTitle();
    }

    @Override public void showDialog(net.kyori.adventure.dialog.DialogLike p0) {
        this.api.showDialog(p0);
    }

    @Override public net.kyori.adventure.pointer.Pointers pointers() {
        return this.api.pointers();
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0) {
        this.api.playSound(p0);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0, double p1, double p2, double p3) {
        this.api.playSound(p0, p1, p2, p3);
    }

    @Override public void playSound(net.kyori.adventure.sound.Sound p0, net.kyori.adventure.sound.Sound.Emitter p1) {
        this.api.playSound(p0, p1);
    }

    @Override public void stopSound(net.kyori.adventure.sound.SoundStop p0) {
        this.api.stopSound(p0);
    }

    @Override public void sendTitlePart(net.kyori.adventure.title.TitlePart p0, java.lang.Object p1) {
        this.api.sendTitlePart(p0, p1);
    }

    @Override public void closeDialog() {
        this.api.closeDialog();
    }

    @Override public void clearResourcePacks() {
        this.api.clearResourcePacks();
    }

    @Override public void sendActionBar(net.kyori.adventure.text.Component p0) {
        this.api.sendActionBar(p0);
    }

    @Override public void forEachAudience(java.util.function.Consumer p0) {
        this.api.forEachAudience(p0);
    }

    @Override public void sendPlayerListFooter(net.kyori.adventure.text.Component p0) {
        this.api.sendPlayerListFooter(p0);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackRequest p0) {
        this.api.sendResourcePacks(p0);
    }

    @Override public void sendPlayerListHeader(net.kyori.adventure.text.Component p0) {
        this.api.sendPlayerListHeader(p0);
    }

    @Override public void hideBossBar(net.kyori.adventure.bossbar.BossBar p0) {
        this.api.hideBossBar(p0);
    }

    @Override public net.kyori.adventure.audience.Audience filterAudience(java.util.function.Predicate p0) {
        return this.api.filterAudience(p0);
    }

    @Override public void deleteMessage(net.kyori.adventure.chat.SignedMessage.Signature p0) {
        this.api.deleteMessage(p0);
    }

    @Override public void removeResourcePacks(java.util.UUID p0, java.util.UUID[] p1) {
        this.api.removeResourcePacks(p0, p1);
    }

    @Override public void removeResourcePacks(java.lang.Iterable p0) {
        this.api.removeResourcePacks(p0);
    }

    @Override public void showBossBar(net.kyori.adventure.bossbar.BossBar p0) {
        this.api.showBossBar(p0);
    }

    @Override public void sendPlayerListHeaderAndFooter(net.kyori.adventure.text.Component p0, net.kyori.adventure.text.Component p1) {
        this.api.sendPlayerListHeaderAndFooter(p0, p1);
    }

    @Override public void sendMessage(net.kyori.adventure.text.ComponentLike p0) {
        this.api.sendMessage(p0);
    }

    @Override public void sendMessage(net.kyori.adventure.text.ComponentLike p0, net.kyori.adventure.chat.ChatType.Bound p1) {
        this.api.sendMessage(p0, p1);
    }

    @Override public void openBook(net.kyori.adventure.inventory.Book.Builder p0) {
        this.api.openBook(p0);
    }

    @Override public void openBook(net.kyori.adventure.inventory.BookLike p0) {
        this.api.openBook(p0);
    }

    @Override public void stopSound(net.kyori.adventure.sound.Sound p0) {
        this.api.stopSound(p0);
    }

    @Override public void showTitle(net.kyori.adventure.title.Title p0) {
        this.api.showTitle(p0);
    }

    @Override public void sendActionBar(net.kyori.adventure.text.ComponentLike p0) {
        this.api.sendActionBar(p0);
    }

    @Override public void sendPlayerListFooter(net.kyori.adventure.text.ComponentLike p0) {
        this.api.sendPlayerListFooter(p0);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackInfoLike p0, net.kyori.adventure.resource.ResourcePackInfoLike[] p1) {
        this.api.sendResourcePacks(p0, p1);
    }

    @Override public void sendResourcePacks(net.kyori.adventure.resource.ResourcePackRequestLike p0) {
        this.api.sendResourcePacks(p0);
    }

    @Override public void sendPlayerListHeader(net.kyori.adventure.text.ComponentLike p0) {
        this.api.sendPlayerListHeader(p0);
    }

    @Override public void deleteMessage(net.kyori.adventure.chat.SignedMessage p0) {
        this.api.deleteMessage(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackRequestLike p0) {
        this.api.removeResourcePacks(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackRequest p0) {
        this.api.removeResourcePacks(p0);
    }

    @Override public void removeResourcePacks(net.kyori.adventure.resource.ResourcePackInfoLike p0, net.kyori.adventure.resource.ResourcePackInfoLike[] p1) {
        this.api.removeResourcePacks(p0, p1);
    }

    @Override public void sendPlayerListHeaderAndFooter(net.kyori.adventure.text.ComponentLike p0, net.kyori.adventure.text.ComponentLike p1) {
        this.api.sendPlayerListHeaderAndFooter(p0, p1);
    }

    @Override public java.util.Optional get(net.kyori.adventure.pointer.Pointer p0) {
        return this.api.get(p0);
    }

    @Override public java.lang.Object getOrDefault(net.kyori.adventure.pointer.Pointer p0, java.lang.Object p1) {
        return this.api.getOrDefault(p0, p1);
    }

    @Override public java.lang.Object getOrDefaultFrom(net.kyori.adventure.pointer.Pointer p0, java.util.function.Supplier p1) {
        return this.api.getOrDefaultFrom(p0, p1);
    }

    /**
     * {@code CraftServer.getServer()}: NMS-сервер для Simple Voice Chat/TAB и
     * для Brigadier-диспетчера (NpcPlugin). Как в Paper, тип —
     * {@code DedicatedServer} (ковариантный возврат).
     */
    public net.minecraft.server.dedicated.DedicatedServer getServer() {
        return this.nmsServer;
    }
}
