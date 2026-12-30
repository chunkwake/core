package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.ComponentLike;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.Particle;
import org.bukkit.Server;
import org.bukkit.World;
import org.bukkit.entity.Player;
import org.bukkit.event.player.PlayerGameModeChangeEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;
import java.util.Set;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.permissions.PermissionAttachmentInfo;
import org.bukkit.plugin.Plugin;

/** {@link Player}: онлайн-игрок Rust-сервера (MVP — всё, что нужно для чата и событий). */
public final class PlayerImpl extends PlayerMore {
    final Player api;
    private final ChunkwakeServer server;
    final UUID id;
    final String name;
    volatile boolean online = true;
    /** Права как у CraftBukkit: {@code PermissibleBase} над {@link #isOp()}. */
    /** Последняя заданная скорость: клиент авторитетен, getVelocity возвращает её. */
    private volatile org.bukkit.util.Vector velocity = new org.bukkit.util.Vector();
    /** Скрытые сущности: UUID -> набор плагинов (`*` — hidePlayer без плагина). */
    private final java.util.Map<UUID, Set<String>> hidden =
            new java.util.concurrent.ConcurrentHashMap<>();
    /** Наборы ресурсов (`addResourcePack`/`setResourcePack`): id → данные. */
    private final java.util.Map<UUID, ResourcePack> packs =
            new java.util.concurrent.ConcurrentHashMap<>();
    private volatile String lastPackHash;
    /** Последний статус набора (`ServerPlayer.resourcePackStatus`). */
    private volatile org.bukkit.event.player.PlayerResourcePackStatusEvent.Status resourcePackStatus;

    /** Один набор ресурсов: URL, SHA-1, JSON подсказки, обязательность. */
    private record ResourcePack(String url, byte[] hash, String prompt, boolean required) {
    }
    /** `Player.setSleepingIgnored`: не мешать спать (Essentials). */
    private boolean sleepingIgnored;
    /** `Player.getLocale`: клиентский язык (по умолчанию `en_us`). */
    private String locale = "en_us";
    private Component listHeader = Component.empty();
    private Component listFooter = Component.empty();
    private String listHeaderLegacy = "";
    private String listFooterLegacy = "";

    PlayerImpl(ChunkwakeServer server, UUID id, String name) {
        this.server = server;
        this.id = id;
        this.name = name;
        this.api = new org.bukkit.craftbukkit.entity.CraftPlayer(this, id, name);
        // NMS-мост: плагины (DecentHolograms/TAB) шлют пакеты через
        // `player.getHandle().connection.send(...)`.
        ((org.bukkit.craftbukkit.entity.CraftPlayer) this.api).bindConnection(id);
    }

    public String getName() { return name; }
    public UUID getUniqueId() { return id; }
    public org.bukkit.entity.EntityType getType() { return org.bukkit.entity.EntityType.PLAYER; }
    /** Атрибут игрока: база и модификаторы те же, что у `/attribute`. */
    public org.bukkit.attribute.AttributeInstance getAttribute(org.bukkit.attribute.Attribute a) {
        return AttributeInstanceImpl.of(() -> id, a);
    }
    public void registerAttribute(org.bukkit.attribute.Attribute a) {}
    /** Версия протокола клиента: через ViaVersion — его собственная, иначе наша. */
    public int getProtocolVersion() {
        int via = Bridge.via != null ? Bridge.via.protocol(id) : -1;
        return via >= 0 ? via : ChunkwakeServer.Unsafe.PROTOCOL;
    }
    public Server getServer() { return server.api; }
    /** Мир игрока — измерение из снимка Rust. */
    public World getWorld() { return server.world(state().dim()).api; }
    public boolean isOnline() { return online; }

    public io.papermc.paper.connection.PlayerGameConnection getConnection() {
        return ConfigurationEvents.game(server, this);
    }

    public void sendLinks(org.bukkit.ServerLinks links) {
        Bridge.world("config " + id + " links " + Links.lines(links.getLinks()));
    }
    public boolean isConnected() { return online; }

    /** Активный счётчик: по умолчанию главный (состояние Rust). */
    private org.bukkit.scoreboard.Scoreboard scoreboard;
    private boolean warnedScoreboard;

    /**
     * {@code Player.getScoreboard()}: главный счётчик, если плагин не подменил.
     *
     * <p>Счётчик из {@code getNewScoreboard()} хранится только в Java и
     * клиенту пока не отправляется; подмена не мешает главному состоянию.
     */
    public org.bukkit.scoreboard.Scoreboard getScoreboard() {
        return this.scoreboard != null ? this.scoreboard : server.mainScoreboard();
    }

    public void setScoreboard(org.bukkit.scoreboard.Scoreboard board) {
        if (board == null) {
            throw new IllegalArgumentException("Scoreboard cannot be null");
        }
        this.scoreboard = board;
        if (board instanceof ScoreboardImpl impl) {
            impl.pushTo(this.api);
        }
        if (!this.warnedScoreboard && board != server.mainScoreboard()) {
            this.warnedScoreboard = true;
            server.logger.fine("Player " + name + " uses a per-player scoreboard; state is sent to the client");
        }
    }

    /** {@code ScoreHolder.getScoreboardName()} для Bukkit scoreboard-записей. */
    public String getScoreboardEntryName() { return name; }

    /** {@code OfflinePlayer#getPlayer}: для онлайн-игрока — он сам. */
    public Player getPlayer() { return this.api; }
    public boolean isOp() { return Bridge.opLevel(id) > 0; }
    public void setOp(boolean op) {
        Bridge.setOp(id, op);
        recalculatePermissions();
    }

    /** Базовые права; при смене op (в т.ч. {@code /op} из Rust) пересчитываются. */
    private PermissibleBase perms() {
        // Единый Permissible из CraftHumanEntity.perm: его подменяет LuckPerms.
        return ((org.bukkit.craftbukkit.entity.CraftHumanEntity) api).perm;
    }

    public boolean hasPermission(String p) { return perms().hasPermission(p); }
    public boolean hasPermission(Permission p) { return perms().hasPermission(p); }
    public boolean isPermissionSet(String p) { return perms().isPermissionSet(p); }
    public boolean isPermissionSet(Permission p) { return perms().isPermissionSet(p); }

    /**
     * {@code Permissible#permissionValue}: Paper API объявляет его default-методом,
     * но наш прокси {@code Stub} не выполняет default-тела, поэтому AxiomPaper
     * получал {@code null} и падал на {@code TriState.ordinal()}.
     */
    public net.kyori.adventure.util.TriState permissionValue(String permission) {
        if (permission == null || !this.isPermissionSet(permission)) {
            return net.kyori.adventure.util.TriState.NOT_SET;
        }
        return this.hasPermission(permission)
                ? net.kyori.adventure.util.TriState.TRUE
                : net.kyori.adventure.util.TriState.FALSE;
    }

    public net.kyori.adventure.util.TriState permissionValue(Permission permission) {
        return this.permissionValue(permission == null ? null : permission.getName());
    }
    public PermissionAttachment addAttachment(Plugin plugin) { return perms().addAttachment(plugin); }
    public PermissionAttachment addAttachment(Plugin plugin, String name, boolean value) {
        return perms().addAttachment(plugin, name, value);
    }
    public PermissionAttachment addAttachment(Plugin plugin, int ticks) { return perms().addAttachment(plugin, ticks); }
    public PermissionAttachment addAttachment(Plugin plugin, String name, boolean value, int ticks) {
        return perms().addAttachment(plugin, name, value, ticks);
    }
    public void removeAttachment(PermissionAttachment attachment) { perms().removeAttachment(attachment); }
    public void recalculatePermissions() {
        perms().recalculatePermissions();
    }
    public Set<PermissionAttachmentInfo> getEffectivePermissions() { return perms().getEffectivePermissions(); }
    public Component name() { return Component.text(name); }
    @Override Player player() { return api; }
    @Override UUID uuid() { return id; }
    @Override ChunkwakeServer host() { return server; }

    /** `Player.getRespawnLocation(boolean)`: точка возрождения (кровать/якорь). */
    public org.bukkit.Location getRespawnLocation(boolean loadLocationAndValidate) {
        String[] f = Bridge.world("srv respawn " + id).trim().split(" ");
        WorldImpl world = f.length < 6 ? null : server.world(f[0]);
        return world == null ? null : new org.bukkit.Location(world.api, Double.parseDouble(f[1]),
                Double.parseDouble(f[2]), Double.parseDouble(f[3]), Float.parseFloat(f[4]), Float.parseFloat(f[5]));
    }

    public void setRespawnLocation(org.bukkit.Location l, boolean force) {
        if (l == null) {
            Bridge.world("srv respawn " + id + " -");
            return;
        }
        WorldImpl.request(l.getWorld(), "srv respawn " + id + " " + l.getX() + " " + l.getY() + " " + l.getZ() + " "
                + l.getYaw() + " " + l.getPitch() + " " + (force ? 1 : 0));
    }

    /** {@code HumanEntity.getLastDeathLocation}: блок последней смерти. */
    public org.bukkit.Location getLastDeathLocation() {
        String[] f = Bridge.world("srv death " + id).trim().split(" ");
        WorldImpl world = f.length < 4 ? null : server.world(f[0]);
        return world == null ? null : new org.bukkit.Location(world.api, Double.parseDouble(f[1]),
                Double.parseDouble(f[2]), Double.parseDouble(f[3]));
    }

    public void setLastDeathLocation(org.bukkit.Location l) {
        if (l == null) {
            Bridge.world("srv death " + id + " -");
        } else {
            WorldImpl.request(l.getWorld(), "srv death " + id + " " + l.getX() + " " + l.getY() + " " + l.getZ());
        }
    }

    public void setBedSpawnLocation(org.bukkit.Location location, boolean force) {
        setRespawnLocation(location, force);
    }

    // ----- достижения и своя граница мира

    public org.bukkit.advancement.AdvancementProgress getAdvancementProgress(
            org.bukkit.advancement.Advancement advancement) {
        return Advancements.progress(this, advancement);
    }

    private volatile WorldBorderImpl shownBorder;

    WorldBorderImpl shownBorder() { return shownBorder; }

    public org.bukkit.WorldBorder getWorldBorder() { return shownBorder; }

    /** Граница только для этого клиента; {@code null} — снова граница мира. */
    public void setWorldBorder(org.bukkit.WorldBorder border) {
        WorldBorderImpl shown = border == null ? null : (WorldBorderImpl) border;
        if (shown != null && !shown.isVirtual() && !getWorld().equals(shown.getWorld())) {
            throw new UnsupportedOperationException(
                    "Cannot set player world border to that of another world");
        }
        shownBorder = shown;
        (shown != null ? shown : (WorldBorderImpl) getWorld().getWorldBorder()).showTo(this);
    }

    public org.bukkit.entity.FishHook getFishHook() {
        for (var e : getWorld().getEntitiesByClass(org.bukkit.entity.FishHook.class)) {
            if (e.getShooter() instanceof Player p && p.getUniqueId().equals(id)) {
                return e;
            }
        }
        return null;
    }

    // ----- полный остаток методов HumanEntity

    public org.bukkit.Location getPotentialRespawnLocation() { return getRespawnLocation(false); }

    private String recipes(String what, java.util.Collection<org.bukkit.NamespacedKey> keys) {
        StringBuilder out = new StringBuilder("srv recipe ").append(id).append(' ').append(what);
        keys.forEach(k -> out.append(' ').append(k));
        return Bridge.world(out.toString()).trim();
    }

    private static int count(String reply) { return reply.isEmpty() ? 0 : Integer.parseInt(reply); }

    public int discoverRecipes(java.util.Collection<org.bukkit.NamespacedKey> keys) {
        return count(recipes("give", keys));
    }

    public int undiscoverRecipes(java.util.Collection<org.bukkit.NamespacedKey> keys) {
        return count(recipes("take", keys));
    }

    public boolean discoverRecipe(org.bukkit.NamespacedKey key) { return discoverRecipes(List.of(key)) != 0; }

    public boolean undiscoverRecipe(org.bukkit.NamespacedKey key) { return undiscoverRecipes(List.of(key)) != 0; }

    public boolean hasDiscoveredRecipe(org.bukkit.NamespacedKey key) {
        return !recipes("has", List.of(key)).isEmpty();
    }

    public java.util.Set<org.bukkit.NamespacedKey> getDiscoveredRecipes() {
        java.util.Set<org.bukkit.NamespacedKey> out = new java.util.LinkedHashSet<>();
        recipes("list", List.of()).lines().map(org.bukkit.NamespacedKey::fromString).forEach(out::add);
        return java.util.Collections.unmodifiableSet(out);
    }

    public boolean isSleepingIgnored() { return this.sleepingIgnored; }

    public void setSleepingIgnored(boolean ignored) { this.sleepingIgnored = ignored; }

    public void setLocale(String locale) {
        this.locale = locale == null ? "en_us" : locale;
    }

    /** `Player.isInWater`: вода или waterlogged-блок в ногах/голове. */
    public boolean isInWater() {
        return inFluid("minecraft:water");
    }

    public boolean isInLava() {
        return inFluid("minecraft:lava");
    }

    public boolean isUnderWater() {
        if (online) {
            // Верх головы чуть ниже глаз: если и там вода — игрок под водой.
            return inFluidAt(0.0, 0.1, "minecraft:water");
        }
        return false;
    }

    private boolean inFluid(String fluid) {
        return inFluidAt(0.0, 0.0, fluid) || inFluidAt(0.0, 0.9, fluid);
    }

    private boolean inFluidAt(double dx, double dy, String fluid) {
        WorldImpl world = WorldImpl.of(getWorld());
        if (world == null || !online) {
            return false;
        }
        var st = state();
        int x = (int) Math.floor(st.x() + dx);
        int y = (int) Math.floor(st.y() + dy);
        int z = (int) Math.floor(st.z());
        String data = WorldImpl.request(world.api, "data " + x + " " + y + " " + z);
        return data.startsWith(fluid + "[") || data.equals(fluid)
                || (fluid.equals("minecraft:water") && data.contains("waterlogged=true"));
    }

    public void sendMessage(String message) {
        // Разговор с `withModality(true)` глушит обычные сообщения.
        if (!conversations.modal()) {
            sendMessage(ChunkwakeServer.legacy(message));
        }
    }

    public void sendMessage(String... messages) {
        for (String m : messages) sendMessage(m);
    }

    public void sendMessage(Component message) {
        if (online) {
            Bridge.sendMessage(id, GsonComponentSerializer.gson().serialize(message));
        }
    }

    public void sendMessage(ComponentLike message) {
        sendMessage(message.asComponent());
    }

    // --- заголовки, action bar, звуки и клиентские блоки ---

    private void playerEffect(String line) {
        if (online) {
            Bridge.world("player " + id + " " + line);
        }
    }

    /** Отправка уже собранной команды частицы (её же использует World-список). */
    void sendParticleCommand(String line) {
        playerEffect(line);
    }

    /**
     * Paper `Player.playEffect(Location, Effect, int)`: клиенту уходит
     * `level_event` с id эффекта и его data, позиция — блок под локацией.
     */
    public void playEffect(org.bukkit.Location location, org.bukkit.Effect effect, int data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (effect == null) {
            throw new IllegalArgumentException("Effect cannot be null");
        }
        playerEffect(EffectWire.command(location, effect, data));
    }

    /** `Player.playEffect(Location, Effect, Object)`: data обязана быть `Integer`. */
    public void playEffect(org.bukkit.Location location, org.bukkit.Effect effect, Object data) {
        if (data == null) {
            throw new IllegalArgumentException("Data cannot be null");
        }
        if (!(data instanceof Integer value)) {
            throw new IllegalArgumentException("Data must be an Integer");
        }
        playEffect(location, effect, value.intValue());
    }

    /**
     * Paper `Player.sendMap(MapView)`: полный кадр карты (128×128, без значков)
     * уходит только этому игроку через `map_item_data`.
     */
    public void sendMap(org.bukkit.map.MapView map) {
        if (map == null) {
            throw new IllegalArgumentException("MapView cannot be null");
        }
        if (!(map instanceof MapViewImpl view) || !view.show(api)) {
            playerEffect(MapWire.command(map));
        }
    }

    /** Время без действий игрока ({@code getLastActionTime}). */
    public java.time.Duration getIdleDuration() {
        String ms = online ? Bridge.world("player " + id + " idle") : "";
        return java.time.Duration.ofMillis(ms.isEmpty() ? 0 : Long.parseLong(ms));
    }

    public void resetIdleDuration() { playerEffect("idlereset"); }

    /** Все `setResourcePack(…)` заменяют ранее выданные наборы (legacy API). */
    public void setResourcePack(String url) {
        legacyPack(url, null, null, false);
    }

    public void setResourcePack(String url, byte[] hash) {
        legacyPack(url, hash, null, false);
    }

    public void setResourcePack(String url, String hashHex) {
        legacyPack(url, hashBytes(hashHex), null, false);
    }

    public void setResourcePack(String url, byte[] hash, boolean required) {
        legacyPack(url, hash, null, required);
    }

    public void setResourcePack(String url, byte[] hash, String prompt) {
        legacyPack(url, hash, promptJson(prompt), false);
    }

    public void setResourcePack(String url, byte[] hash, Component prompt) {
        legacyPack(url, hash, promptJson(prompt), false);
    }

    public void setResourcePack(String url, byte[] hash, String prompt, boolean required) {
        legacyPack(url, hash, promptJson(prompt), required);
    }

    public void setResourcePack(String url, byte[] hash, Component prompt, boolean required) {
        legacyPack(url, hash, promptJson(prompt), required);
    }

    public void setResourcePack(String url, String hashHex, boolean required, Component prompt) {
        legacyPack(url, hashBytes(hashHex), promptJson(prompt), required);
    }

    public void setResourcePack(UUID pack, String url, byte[] hash, String prompt, boolean required) {
        pushPack(pack, url, hash, promptJson(prompt), required);
    }

    public void setResourcePack(UUID pack, String url, byte[] hash, Component prompt, boolean required) {
        pushPack(pack, url, hash, promptJson(prompt), required);
    }

    public void setResourcePack(UUID pack, String url, String hashHex, Component prompt, boolean required) {
        pushPack(pack, url, hashBytes(hashHex), promptJson(prompt), required);
    }

    public void addResourcePack(UUID pack, String url, byte[] hash, String prompt, boolean required) {
        pushPack(pack, url, hash, promptJson(prompt), required);
    }

    public void removeResourcePack(UUID pack) {
        if (packs.remove(pack) != null) {
            playerEffect(ResourcePackWire.pop(pack));
            if (packs.isEmpty()) {
                lastPackHash = null;
            }
        }
    }

    public void removeResourcePacks() {
        clearPacks();
    }

    public void clearResourcePacks() {
        clearPacks();
    }

    public boolean hasResourcePack() {
        return !packs.isEmpty();
    }

    public String getResourcePackHash() {
        return lastPackHash;
    }

    public org.bukkit.event.player.PlayerResourcePackStatusEvent.Status getResourcePackStatus() {
        return resourcePackStatus;
    }

    /**
     * `ServerCommonPacketListenerImpl.handleResourcePackResponse`: запомнить
     * статус и отключить, если обязательный набор отклонён или не скачался.
     */
    public void resourcePackStatus(
            UUID pack,
            org.bukkit.event.player.PlayerResourcePackStatusEvent.Status status) {
        packCallbacks.received(pack, status.ordinal(), api);
        resourcePackStatus = status;
        ResourcePack info = packs.get(pack);
        if (info == null || !info.required()) {
            return;
        }
        Component reason = switch (status) {
            case SUCCESSFULLY_LOADED, ACCEPTED, DOWNLOADED -> null;
            case DECLINED -> Component.translatable("multiplayer.disconnect.resource_pack_declined");
            default -> Component.translatable("multiplayer.disconnect.resource_pack_failed_download");
        };
        if (reason != null) {
            kick(reason, org.bukkit.event.player.PlayerKickEvent.Cause.RESOURCE_PACK_REJECTION);
        }
    }

    private void clearPacks() {
        boolean any = !packs.isEmpty();
        packs.clear();
        lastPackHash = null;
        if (any) {
            playerEffect(ResourcePackWire.popAll());
        }
    }

    private void legacyPack(String url, byte[] hash, String prompt, boolean required) {
        if (!packs.isEmpty()) {
            packs.clear();
            playerEffect(ResourcePackWire.popAll());
        }
        byte[] realHash = hash != null && hash.length != 0 ? hash : null;
        UUID pack = UUID.nameUUIDFromBytes(
                (realHash != null ? Hex.encode(realHash) : url)
                        .getBytes(java.nio.charset.StandardCharsets.UTF_8));
        pushPack(pack, url, realHash, prompt, required);
    }

    private void pushPack(UUID pack, String url, byte[] hash, String prompt, boolean required) {
        packs.put(pack, new ResourcePack(url, hash, prompt, required));
        lastPackHash = hash == null || hash.length == 0 ? null : Hex.encode(hash);
        playerEffect(ResourcePackWire.push(pack, url, hash, prompt, required));
    }

    private static String promptJson(String prompt) {
        if (prompt == null || prompt.isEmpty()) {
            return null;
        }
        return promptJson(net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer
                .legacySection().deserialize(prompt));
    }

    private static String promptJson(Component prompt) {
        return prompt == null ? null : GsonComponentSerializer.gson().serialize(prompt);
    }

    private static byte[] hashBytes(String hash) {
        if (hash == null || hash.isEmpty()) {
            return null;
        }
        try {
            return Hex.decode(hash);
        } catch (IllegalArgumentException error) {
            return null;
        }
    }

    private void spawnParticle0(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed,
            Object data, boolean force) {
        spawnParticle0(particle, x, y, z, count, offsetX, offsetY, offsetZ,
                speed, speed, speed, Particle.RandomizationType.DEFAULT, data, force);
    }

    private void spawnParticle0(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ,
            double speedX, double speedY, double speedZ,
            Particle.RandomizationType randomization, Object data, boolean force) {
        String line = ParticleWire.command(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speedX, speedY, speedZ, randomization, data, force);
        if (line != null) {
            sendParticleCommand(line);
        }
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            Object data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, 0.0, 0.0, 0.0, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, null, false);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            double offsetX, double offsetY, double offsetZ) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count) {
        spawnParticle0(particle, x, y, z, count, 0.0, 0.0, 0.0, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            double offsetX, double offsetY, double offsetZ, Object data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, Object data) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            Object data) {
        spawnParticle0(particle, x, y, z, count, 0.0, 0.0, 0.0, 0.0, data, false);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed,
            Object data, boolean force) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, data, force);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed,
            Object data, boolean force) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, data, force);
    }

    /** Paper-ядро `Player.spawnParticle`: скорость по осям и randomization. */
    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ,
            double speedX, double speedY, double speedZ, Object data, boolean force,
            Particle.RandomizationType randomizationType) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speedX, speedY, speedZ,
                randomizationType, data, force);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, 0.0, 0.0, 0.0, 0.0, null, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed, Object data) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, data, false);
    }

    public void spawnParticle(Particle particle, org.bukkit.Location location, int count,
            double offsetX, double offsetY, double offsetZ, double speed, Object data) {
        if (location == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        spawnParticle0(particle, location.getX(), location.getY(), location.getZ(),
                count, offsetX, offsetY, offsetZ, speed, data, false);
    }

    public void spawnParticle(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ, double speed) {
        spawnParticle0(particle, x, y, z, count,
                offsetX, offsetY, offsetZ, speed, null, false);
    }

    private void sendTabList() {
        String header = GsonComponentSerializer.gson().serialize(listHeader);
        String footer = GsonComponentSerializer.gson().serialize(listFooter);
        playerEffect("tablist "
                + java.util.HexFormat.of().formatHex(header.getBytes(java.nio.charset.StandardCharsets.UTF_8))
                + " "
                + java.util.HexFormat.of().formatHex(footer.getBytes(java.nio.charset.StandardCharsets.UTF_8)));
    }

    private static String legacyText(Component component) {
        return net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer
                .legacySection().serialize(component);
    }

    public void setPlayerListHeader(String header) {
        listHeaderLegacy = header == null ? "" : header;
        listHeader = header == null ? Component.empty() : ChunkwakeServer.legacy(header);
        sendTabList();
    }

    public void setPlayerListFooter(String footer) {
        listFooterLegacy = footer == null ? "" : footer;
        listFooter = footer == null ? Component.empty() : ChunkwakeServer.legacy(footer);
        sendTabList();
    }

    public void setPlayerListHeaderFooter(String header, String footer) {
        listHeaderLegacy = header == null ? "" : header;
        listFooterLegacy = footer == null ? "" : footer;
        listHeader = header == null ? Component.empty() : ChunkwakeServer.legacy(header);
        listFooter = footer == null ? Component.empty() : ChunkwakeServer.legacy(footer);
        sendTabList();
    }

    public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent header,
            net.md_5.bungee.api.chat.BaseComponent footer) {
        setPlayerListHeaderFooter(
                header == null ? null : net.md_5.bungee.api.chat.TextComponent.toLegacyText(header),
                footer == null ? null : net.md_5.bungee.api.chat.TextComponent.toLegacyText(footer));
    }

    public void setPlayerListHeaderFooter(net.md_5.bungee.api.chat.BaseComponent[] header,
            net.md_5.bungee.api.chat.BaseComponent[] footer) {
        setPlayerListHeaderFooter(
                header == null ? null : net.md_5.bungee.api.chat.TextComponent.toLegacyText(header),
                footer == null ? null : net.md_5.bungee.api.chat.TextComponent.toLegacyText(footer));
    }

    public Component playerListHeader() { return listHeader.equals(Component.empty()) ? null : listHeader; }
    public Component playerListFooter() { return listFooter.equals(Component.empty()) ? null : listFooter; }
    public String getPlayerListHeader() { return listHeaderLegacy; }
    public String getPlayerListFooter() { return listFooterLegacy; }

    public void sendPlayerListHeader(Component header) {
        listHeader = header == null ? Component.empty() : header;
        listHeaderLegacy = legacyText(listHeader);
        sendTabList();
    }

    public void sendPlayerListHeader(ComponentLike header) {
        sendPlayerListHeader(header == null ? null : header.asComponent());
    }

    public void sendPlayerListFooter(Component footer) {
        listFooter = footer == null ? Component.empty() : footer;
        listFooterLegacy = legacyText(listFooter);
        sendTabList();
    }

    public void sendPlayerListFooter(ComponentLike footer) {
        sendPlayerListFooter(footer == null ? null : footer.asComponent());
    }

    public void sendPlayerListHeaderAndFooter(Component header, Component footer) {
        listHeader = header == null ? Component.empty() : header;
        listFooter = footer == null ? Component.empty() : footer;
        listHeaderLegacy = legacyText(listHeader);
        listFooterLegacy = legacyText(listFooter);
        sendTabList();
    }

    public void sendPlayerListHeaderAndFooter(ComponentLike header, ComponentLike footer) {
        sendPlayerListHeaderAndFooter(header == null ? null : header.asComponent(),
                footer == null ? null : footer.asComponent());
    }

    private void titlePart(String part, Component component) {
        if (component != null) {
            playerEffect("title " + part + " "
                    + GsonComponentSerializer.gson().serialize(component));
        }
    }

    private void titleTimes(int fadeIn, int stay, int fadeOut) {
        playerEffect("times " + fadeIn + " " + stay + " " + fadeOut);
    }

    public void sendActionBar(String message) {
        sendActionBar(ChunkwakeServer.legacy(message));
    }

    public void sendActionBar(char alternateChar, String message) {
        sendActionBar(message);
    }

    public void sendActionBar(Component message) {
        titlePart("actionbar", message);
    }

    public void sendActionBar(ComponentLike message) {
        sendActionBar(message.asComponent());
    }

    public void sendActionBar(net.md_5.bungee.api.chat.BaseComponent[] message) {
        sendActionBar(ChunkwakeServer.legacy(
                net.md_5.bungee.api.chat.TextComponent.toLegacyText(message)));
    }

    public void sendTitle(String title, String subtitle) {
        sendTitle(title, subtitle, 10, 70, 20);
    }

    public void sendTitle(String title, String subtitle, int fadeIn, int stay, int fadeOut) {
        if (title != null) {
            titlePart("title", ChunkwakeServer.legacy(title));
        }
        if (subtitle != null) {
            titlePart("subtitle", ChunkwakeServer.legacy(subtitle));
        }
        titleTimes(fadeIn, stay, fadeOut);
    }

    public void showTitle(com.destroystokyo.paper.Title title) {
        if (title != null) {
            sendTitle(net.md_5.bungee.api.chat.TextComponent.toLegacyText(title.getTitle()),
                    net.md_5.bungee.api.chat.TextComponent.toLegacyText(title.getSubtitle()),
                    title.getFadeIn(), title.getStay(), title.getFadeOut());
        }
    }

    public void showTitle(net.md_5.bungee.api.chat.BaseComponent title) {
        sendTitle(net.md_5.bungee.api.chat.TextComponent.toLegacyText(title), null);
    }

    public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] title) {
        sendTitle(net.md_5.bungee.api.chat.TextComponent.toLegacyText(title), null);
    }

    public void showTitle(net.md_5.bungee.api.chat.BaseComponent title,
            net.md_5.bungee.api.chat.BaseComponent subtitle, int fadeIn, int stay, int fadeOut) {
        sendTitle(net.md_5.bungee.api.chat.TextComponent.toLegacyText(title),
                net.md_5.bungee.api.chat.TextComponent.toLegacyText(subtitle),
                fadeIn, stay, fadeOut);
    }

    public void showTitle(net.md_5.bungee.api.chat.BaseComponent[] title,
            net.md_5.bungee.api.chat.BaseComponent[] subtitle, int fadeIn, int stay, int fadeOut) {
        sendTitle(net.md_5.bungee.api.chat.TextComponent.toLegacyText(title),
                net.md_5.bungee.api.chat.TextComponent.toLegacyText(subtitle),
                fadeIn, stay, fadeOut);
    }

    public void showTitle(net.kyori.adventure.title.Title title) {
        if (title == null) {
            return;
        }
        titlePart("title", title.title());
        titlePart("subtitle", title.subtitle());
        net.kyori.adventure.title.Title.Times times = title.times();
        if (times != null) {
            titleTimes((int) (times.fadeIn().toMillis() / 50),
                    (int) (times.stay().toMillis() / 50),
                    (int) (times.fadeOut().toMillis() / 50));
        }
    }

    public void clearTitle() {
        playerEffect("cleartitle 0");
    }

    public void resetTitle() {
        playerEffect("cleartitle 1");
    }

    public void sendTitlePart(net.kyori.adventure.title.TitlePart<?> part, Object value) {
        if (part == net.kyori.adventure.title.TitlePart.TITLE) {
            titlePart("title", asComponent(value));
        } else if (part == net.kyori.adventure.title.TitlePart.SUBTITLE) {
            titlePart("subtitle", asComponent(value));
        } else if (part == net.kyori.adventure.title.TitlePart.TIMES
                && value instanceof net.kyori.adventure.title.Title.Times times) {
            titleTimes((int) (times.fadeIn().toMillis() / 50),
                    (int) (times.stay().toMillis() / 50),
                    (int) (times.fadeOut().toMillis() / 50));
        }
    }

    private static Component asComponent(Object value) {
        if (value instanceof Component component) {
            return component;
        }
        if (value instanceof ComponentLike like) {
            return like.asComponent();
        }
        return value == null ? null : Component.text(value.toString());
    }

    private static String soundName(Object sound) {
        if (sound instanceof org.bukkit.Sound bukkit) {
            return bukkit.getKey().toString();
        }
        if (sound instanceof net.kyori.adventure.sound.Sound adventure) {
            return adventure.name().asString();
        }
        String name = String.valueOf(sound);
        return name.contains(":") ? name : "minecraft:" + name;
    }

    private static String soundSource(Object source) {
        if (source == null) {
            return "MASTER";
        }
        if (source instanceof org.bukkit.SoundCategory category) {
            return category.name();
        }
        return source.toString().toUpperCase(java.util.Locale.ROOT);
    }

    private void playSoundAt(Object sound, Object source, double x, double y, double z,
            float volume, float pitch) {
        playerEffect("sound " + soundName(sound) + " " + soundSource(source)
                + " " + x + " " + y + " " + z + " " + volume + " " + pitch);
    }

    /** Позиционный звук от имени мира: мир сам решает, каким игрокам его отправить. */
    void worldSound(Object sound, Object source, double x, double y, double z,
            float volume, float pitch) {
        playSoundAt(sound, source, x, y, z, volume, pitch);
    }

    public void playSound(org.bukkit.Location location, org.bukkit.Sound sound,
            org.bukkit.SoundCategory source, float volume, float pitch) {
        if (location != null && sound != null) {
            playSoundAt(sound, source, location.getX(), location.getY(), location.getZ(), volume, pitch);
        }
    }

    public void playSound(org.bukkit.Location location, String sound, float volume, float pitch) {
        if (location != null && sound != null) {
            playSoundAt(sound, null, location.getX(), location.getY(), location.getZ(), volume, pitch);
        }
    }

    public void playSound(org.bukkit.Location location, org.bukkit.Sound sound,
            float volume, float pitch) {
        playSound(location, sound, org.bukkit.SoundCategory.MASTER, volume, pitch);
    }

    public void playSound(org.bukkit.Location location, String sound,
            org.bukkit.SoundCategory source, float volume, float pitch) {
        if (location != null && sound != null) {
            playSoundAt(sound, source, location.getX(), location.getY(), location.getZ(), volume, pitch);
        }
    }

    public void playSound(org.bukkit.Location location, org.bukkit.Sound sound,
            org.bukkit.SoundCategory source, float volume, float pitch, long seed) {
        playSound(location, sound, source, volume, pitch);
    }

    public void playSound(org.bukkit.Location location, String sound,
            org.bukkit.SoundCategory source, float volume, float pitch, long seed) {
        playSound(location, sound, source, volume, pitch);
    }

    /** Звук, привязанный к сущности: клиент ведёт его за ней (`sound_entity`). */
    void entitySound(int entityId, Object sound, Object source, float volume, float pitch,
            long seed) {
        playerEffect(SoundWire.entity(entityId, soundName(sound), soundSource(source),
                volume, pitch, seed));
    }

    public void playSound(org.bukkit.entity.Entity entity, org.bukkit.Sound sound,
            float volume, float pitch) {
        playSound(entity, sound, org.bukkit.SoundCategory.MASTER, volume, pitch, 0L);
    }

    public void playSound(org.bukkit.entity.Entity entity, String sound,
            float volume, float pitch) {
        playSound(entity, sound, org.bukkit.SoundCategory.MASTER, volume, pitch, 0L);
    }

    public void playSound(org.bukkit.entity.Entity entity, org.bukkit.Sound sound,
            org.bukkit.SoundCategory source, float volume, float pitch) {
        playSound(entity, sound, source, volume, pitch, 0L);
    }

    public void playSound(org.bukkit.entity.Entity entity, String sound,
            org.bukkit.SoundCategory source, float volume, float pitch) {
        playSound(entity, sound, source, volume, pitch, 0L);
    }

    public void playSound(org.bukkit.entity.Entity entity, org.bukkit.Sound sound,
            org.bukkit.SoundCategory source, float volume, float pitch, long seed) {
        if (entity != null && sound != null) {
            entitySound(entity.getEntityId(), sound, source, volume, pitch, seed);
        }
    }

    public void playSound(org.bukkit.entity.Entity entity, String sound,
            org.bukkit.SoundCategory source, float volume, float pitch, long seed) {
        if (entity != null && sound != null) {
            entitySound(entity.getEntityId(), sound, source, volume, pitch, seed);
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound, double x, double y, double z) {
        if (sound != null) {
            playSoundAt(sound, sound.source(), x, y, z, sound.volume(), sound.pitch());
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound) {
        if (sound != null) {
            org.bukkit.Location at = getLocation();
            playSound(sound, at.getX(), at.getY(), at.getZ());
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound,
            io.papermc.paper.math.Position position) {
        if (sound != null && position != null) {
            playSound(sound, position.x(), position.y(), position.z());
        }
    }

    public void playSound(net.kyori.adventure.sound.Sound sound,
            net.kyori.adventure.sound.Sound.Emitter emitter) {
        if (sound == null) {
            return;
        }
        if (emitter instanceof org.bukkit.entity.Entity entity) {
            org.bukkit.Location at = entity.getLocation();
            playSound(sound, at.getX(), at.getY(), at.getZ());
        } else {
            playSound(sound);
        }
    }

    public void stopSound(String sound) {
        if (sound != null) {
            playerEffect("stopsound " + soundName(sound) + " *");
        }
    }

    public void stopSound(org.bukkit.Sound sound) {
        if (sound != null) {
            stopSound(sound.getKey().toString());
        }
    }

    public void stopSound(org.bukkit.SoundCategory source) {
        playerEffect("stopsound * " + soundSource(source));
    }

    public void stopSound(String sound, org.bukkit.SoundCategory source) {
        if (sound != null) {
            playerEffect("stopsound " + soundName(sound) + " " + soundSource(source));
        }
    }

    public void stopSound(org.bukkit.Sound sound, org.bukkit.SoundCategory source) {
        if (sound != null) {
            playerEffect("stopsound " + sound.getKey() + " " + soundSource(source));
        }
    }

    public void stopSound(net.kyori.adventure.sound.Sound sound) {
        if (sound != null) {
            stopSound(sound.name().asString(), org.bukkit.SoundCategory.valueOf(
                    sound.source().name()));
        }
    }

    public void stopSound(net.kyori.adventure.sound.SoundStop stop) {
        if (stop == null) {
            return;
        }
        net.kyori.adventure.key.Key key = stop.sound();
        net.kyori.adventure.sound.Sound.Source source = stop.source();
        playerEffect("stopsound " + (key == null ? "*" : key.asString())
                + " " + (source == null ? "*" : source.name()));
    }

    public void sendBlockChange(org.bukkit.Location location,
            org.bukkit.block.data.BlockData data) {
        if (location != null && data != null) {
            playerEffect("block " + location.getBlockX() + " " + location.getBlockY()
                    + " " + location.getBlockZ() + " " + data.getAsString());
        }
    }

    public void sendBlockChange(org.bukkit.Location location,
            org.bukkit.Material material, byte data) {
        if (location != null && material != null && material.isBlock()) {
            sendBlockChange(location, material.createBlockData());
        }
    }

    public void sendBlockChanges(Collection<org.bukkit.block.BlockState> blocks) {
        sendBlockChanges(blocks, true);
    }

    public void sendBlockChanges(Collection<org.bukkit.block.BlockState> blocks,
            boolean suppressLightUpdates) {
        if (blocks == null) {
            return;
        }
        StringBuilder line = new StringBuilder("blocks");
        int count = 0;
        for (org.bukkit.block.BlockState block : blocks) {
            if (block == null) {
                continue;
            }
            BlockChangeWire.append(line, block.getX(), block.getY(), block.getZ(),
                    block.getBlockData().getAsString());
            if (++count == BlockChangeWire.BATCH) {
                playerEffect(line.toString());
                line = new StringBuilder("blocks");
                count = 0;
            }
        }
        if (count != 0) {
            playerEffect(line.toString());
        }
    }

    // --- состояние из Rust-сессии ---

    /** Снимок игрока: здоровье, голод, режим, инвентарь в индексах Bukkit. */
    record State(double health, int food, float saturation, float exhaustion, int gameMode,
            int selected, double x, double y, double z, float yaw, float pitch, Contents contents, int level, float exp, int totalExp, boolean sneaking,
            String dim, String[] head) {
        /** Поле первой строки снимка (вторая половина — {@code live::Extra}). */
        String more(int i, String fallback) {
            return i < head.length ? head[i] : fallback;
        }

        int num(int i, int fallback) {
            return i < head.length ? Integer.parseInt(head[i]) : fallback;
        }

        double maxHealth() {
            return head.length > 31 ? Float.parseFloat(head[31]) : 20.0;
        }

        float real(int i) {
            return i < head.length ? Float.parseFloat(head[i]) : 0f;
        }

        /** Слот Bukkit строкой Rust; пустой — {@code -}. */
        String slot(int index) { return contents.slot(index); }
        List<org.bukkit.potion.PotionEffect> effects() { return contents.effects(); }

        static State parse(String text) {
            String[] lines = text.split("\n", -1);
            String[] h = lines[0].split(" ");
            return new State(Double.parseDouble(h[0]), Integer.parseInt(h[1]), Float.parseFloat(h[2]),
                    Float.parseFloat(h[3]), Integer.parseInt(h[4]), Integer.parseInt(h[5]),
                    Double.parseDouble(h[6]), Double.parseDouble(h[7]), Double.parseDouble(h[8]),
                    Float.parseFloat(h[9]), Float.parseFloat(h[10]), new Contents(lines),
                    h.length > 13 ? Integer.parseInt(h[11]) : 0, h.length > 13 ? Float.parseFloat(h[12]) : 0,
                    h.length > 13 ? Integer.parseInt(h[13]) : 0,
                    h.length > 14 && h[14].equals("1"),
                    h.length > 15 ? h[15] : WorldImpl.OVERWORLD, h);
        }
    }

    /**
     * Предметы и эффекты снимка. Снимок меняется на каждый шаг игрока, а
     * инвентарь в нём спрашивают редко, поэтому стопки разбираются только при
     * первом обращении.
     */
    static final class Contents {
        private final String[] lines;
        private List<org.bukkit.potion.PotionEffect> effects;

        Contents(String[] lines) {
            this.lines = lines;
        }

        /** Строка {@code c <стопка>} есть, только когда на курсоре что-то лежит. */
        String cursor() {
            String last = lines[lines.length - 1];
            return lines.length > 1 + InventoryImpl.SIZE && last.startsWith("c ") ? last.substring(2) : "-";
        }

        String slot(int index) {
            return index + 1 < lines.length ? lines[index + 1] : "-";
        }

        synchronized List<org.bukkit.potion.PotionEffect> effects() {
            parse();
            return effects;
        }

        private void parse() {
            if (effects != null) {
                return;
            }
            effects = new ArrayList<>();
            for (int i = 1 + InventoryImpl.SIZE; i < lines.length; i++) {
                String[] e = lines[i].split(" ");
                if (e.length >= 5 && e[0].equals("e")) {
                    var type = org.bukkit.Registry.EFFECT.get(org.bukkit.NamespacedKey.fromString(e[1]));
                    if (type != null) {
                        boolean ambient = e.length > 5 && e[5].equals("1");
                        boolean icon = e.length <= 6 || e[6].equals("1");
                        effects.add(new org.bukkit.potion.PotionEffect(type, Integer.parseInt(e[3]),
                                Integer.parseInt(e[2]), ambient, e[4].equals("1"), icon));
                    }
                }
            }
        }
    }

    /**
     * Последнее состояние и его отпечаток. Пишется одним присваиванием: геттеры
     * зовут и асинхронные потоки, и два отдельных поля могли бы навсегда
     * связать новый отпечаток со старым состоянием.
     */
    record Seen(long version, State state) { }

    private volatile Seen last;
    private final InventoryImpl inventory = new InventoryImpl(this);

    /** Текущий снимок; после выхода — последний известный. */
    @Override
    State state() {
        if (online) {
            // Сначала дешёвый отпечаток: пока состояние не менялось, разбор
            // снимается с прошлого результата. Значения те же, что отдавал
            // пересбор снимка на каждый геттер.
            long version = Bridge.playerVersion(id);
            Seen seen = last;
            if (version >= 0 && seen != null && version == seen.version()) {
                return seen.state();
            }
            String text = Bridge.playerState(id);
            if (text != null) {
                State state = State.parse(text);
                last = new Seen(version, state);
                return state;
            }
        }
        Seen seen = last;
        if (seen == null) {
            // `PlayerLoginEvent`: в мире игрока ещё нет — обычный новичок на точке появления.
            org.bukkit.Location at = server.world(WorldImpl.OVERWORLD).api.getSpawnLocation();
            return State.parse("20.0 20 5.0 0.0 0 0 " + at.getX() + " " + at.getY() + " " + at.getZ()
                    + " 0 0 0 0 0 0 " + WorldImpl.OVERWORLD);
        }
        return seen.state();
    }

    /** Каналы, которые клиент объявил через `minecraft:register`. */
    private final Set<String> channels = java.util.concurrent.ConcurrentHashMap.newKeySet();

    public void sendPluginMessage(Plugin source, String channel, byte[] message) {
        // Как CraftPlayer: клиент сам объявляет каналы через `minecraft:register`.
        if (channels.contains(channel)) {
            sendPayload(channel, message);
        }
    }

    public void addChannel(String channel) {
        if (channel != null) {
            this.channels.add(channel);
        }
    }

    public void removeChannel(String channel) {
        if (channel != null) {
            this.channels.remove(channel);
        }
    }

    public Set<String> getListeningPluginChannels() {
        return Set.copyOf(channels);
    }

    private void sendPayload(String channel, byte[] message) {
        control("payload " + channel + " " + java.util.HexFormat.of().formatHex(message));
    }

    void sendSupportedChannels(Set<String> incoming) {
        if (!incoming.isEmpty()) {
            sendPayload("minecraft:register",
                    String.join(" ", incoming).getBytes(java.nio.charset.StandardCharsets.UTF_8));
        }
    }

    /** Сообщение канала от клиента: регистрация каналов или данные плагину. */
    void pluginMessage(String channel, byte[] data) {
        boolean register = channel.equals("minecraft:register");
        if (register || channel.equals("minecraft:unregister")) {
            for (String name : new String(data, java.nio.charset.StandardCharsets.UTF_8).split(" ")) {
                if (name.isEmpty()) {
                    continue;
                }
                if (register ? channels.add(name) : channels.remove(name)) {
                    server.api.getPluginManager().callEvent(register
                            ? new org.bukkit.event.player.PlayerRegisterChannelEvent(api, name)
                            : new org.bukkit.event.player.PlayerUnregisterChannelEvent(api, name));
                }
            }
            return;
        }
        server.getMessenger().dispatchIncomingMessage(api, channel, data);
    }

    /** {@code ServerPlayer.attack}: удар проходит тем же путём, что и от клиента. */
    public void attack(org.bukkit.entity.Entity target) {
        control("attack " + target.getEntityId());
    }

    @Override
    void control(String line) {
        if (online) {
            Bridge.playerControl(id, line);
        }
    }

    // --- таблички ---

    /** {@code Player.openSign}: события с причиной {@code PLUGIN}, затем редактор у клиента. */
    public void openSign(org.bukkit.block.Sign sign, org.bukkit.block.sign.Side side) {
        if (sign == null || !sign.isPlaced() || sign.getWorld() != getWorld()) {
            throw new IllegalArgumentException("Sign must be placed in the player's world");
        }
        org.bukkit.block.Block b = sign.getBlock();
        if (Events.openSignEvents(api, b, side, io.papermc.paper.event.player.PlayerOpenSignEvent.Cause.PLUGIN)) {
            control("opensign " + b.getX() + " " + b.getY() + " " + b.getZ() + " " + side.name());
        }
    }

    public void openSign(org.bukkit.block.Sign sign) { openSign(sign, org.bukkit.block.sign.Side.FRONT); }

    // --- метаданные и PDC ---

    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
        server.metadata().players.setMetadata(api, key, value);
    }
    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) {
        return server.metadata().players.getMetadata(api, key);
    }
    public boolean hasMetadata(String key) { return server.metadata().players.hasMetadata(api, key); }
    public void removeMetadata(String key, org.bukkit.plugin.Plugin owner) {
        server.metadata().players.removeMetadata(api, key, owner);
    }

    private volatile PdcImpl pdc;

    /**
     * PDC игрока — {@code BukkitValues} его {@code playerdata}: держит Rust,
     * правка сразу уходит туда и сохраняется с игроком.
     */
    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        PdcImpl p = pdc;
        if (p == null) {
            synchronized (this) {
                if (pdc == null) {
                    java.util.Map<String, Object> tags = new java.util.LinkedHashMap<>();
                    if (Bridge.table != null) {
                        String json = Bridge.world("pdc " + id);
                        if (!json.isEmpty()) {
                            tags.putAll(PdcImpl.Nbt.decode(
                                    com.google.gson.JsonParser.parseString(json).getAsJsonObject()));
                        }
                    }
                    pdc = new PdcImpl(tags, t -> {
                        if (Bridge.table != null) {
                            Bridge.world("pdc " + id + " " + PdcImpl.Nbt.encode(t));
                        }
                    });
                }
                p = pdc;
            }
        }
        return p.api;
    }

    // --- профиль, адрес и кик ---

    /** Профиль с входа (свойства session server); до входа — только имя и UUID. */
    volatile ProfileImpl profile;
    volatile java.net.InetSocketAddress address;
    /** Сообщение о выходе из {@code PlayerKickEvent}: {@code quit} шлёт его с {@code KICKED}. */
    volatile Component kickLeaveMessage;
    volatile boolean kicked;

    /** Как {@code CraftPlayer.getPlayerProfile}: копия, правки не меняют игрока. */
    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() {
        ProfileImpl p = profile;
        return p != null ? p.clone() : new ProfileImpl(id, name);
    }

    public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile p) {
        ProfileImpl copy = new ProfileImpl(id, name);
        copy.setProperties(p.getProperties());
        profile = copy;
        server.rememberProfile(copy);
        if (Bridge.world != null) {
            String value = "";
            String signature = "";
            for (com.destroystokyo.paper.profile.ProfileProperty property : copy.getProperties()) {
                if ("textures".equals(property.getName())) {
                    value = property.getValue();
                    signature = property.getSignature() == null ? "" : property.getSignature();
                    break;
                }
            }
            try {
                Bridge.world("setprofile " + id + " " + value + " " + signature);
            } catch (RuntimeException ignored) {
                // Без Rust-ядра (юнит-тесты) профиль остаётся только в Java.
            }
        }
    }

    /** Как {@code CraftPlayer.getAddress}: без соединения — loopback:0. */
    public java.net.InetSocketAddress getVirtualHost() { return ConfigurationEvents.virtualHost(id); }

    public java.net.InetSocketAddress getAddress() {
        java.net.InetSocketAddress a = address;
        return a != null ? a : new java.net.InetSocketAddress(java.net.InetAddress.getLoopbackAddress(), 0);
    }

    public void kickPlayer(String message) {
        kick(message == null ? Component.empty() : ChunkwakeServer.legacy(message),
                org.bukkit.event.player.PlayerKickEvent.Cause.PLUGIN);
    }

    /**
     * {@code ServerGamePacketListenerImpl.disconnect} Paper: {@code PlayerKickEvent}
     * с сообщением о выходе {@code multiplayer.player.left}, отмена — игрок остаётся.
     */
    public void kick(Component reason, org.bukkit.event.player.PlayerKickEvent.Cause cause) {
        if (!online) {
            return;
        }
        var e = fireKick(reason == null ? Component.empty() : reason, cause);
        if (e != null) {
            control("kick " + GsonComponentSerializer.gson().serialize(e.reason()));
        }
    }

    /** Событие кика; {@code null} — отменено. */
    private org.bukkit.event.player.PlayerKickEvent fireKick(Component reason,
            org.bukkit.event.player.PlayerKickEvent.Cause cause) {
        Component leave = Component.translatable("multiplayer.player.left",
                net.kyori.adventure.text.format.NamedTextColor.YELLOW, Component.text(name));
        var e = new org.bukkit.event.player.PlayerKickEvent(api, reason, leave, cause);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled()) {
            return null;
        }
        kickLeaveMessage = e.leaveMessage();
        kicked = true;
        return e;
    }

    /** Кик сервером (команды, бан): {@code ПРИЧИНА\n<json>} → {@code c} или JSON причины. */
    String kickEvent(String arg) {
        int nl = arg.indexOf('\n');
        var cause = org.bukkit.event.player.PlayerKickEvent.Cause.valueOf(arg.substring(0, nl));
        Component reason = GsonComponentSerializer.gson().deserialize(arg.substring(nl + 1));
        var e = fireKick(reason, cause);
        return e == null ? "c" : GsonComponentSerializer.gson().serialize(e.reason());
    }

    public PlayerInventory getInventory() { return inventory.api; }

    /** Переслать клиенту актуальный инвентарь (Bukkit {@code Player.updateInventory}). */
    public void updateInventory() { playerEffect("inventory"); }

    /**
     * Устаревший {@code Player.getItemInHand()}: CraftHumanEntity
     * делегирует его в handle, поэтому метод должен быть здесь.
     * GriefPrevention вызывает {@code getItemInHand().getType()} и падал
     * на null.
     */
    public org.bukkit.inventory.ItemStack getItemInHand() {
        return inventory.api.getItemInMainHand();
    }

    public void setItemInHand(org.bukkit.inventory.ItemStack item) {
        inventory.api.setItemInMainHand(item);
    }

    /** `CommandSender.spigot()`: SkinsRestorer и другие шлют BaseComponent. */
    public org.bukkit.entity.Player.Spigot spigot() {
        return new SpigotImpl(this);
    }

    static final class SpigotImpl extends org.bukkit.entity.Player.Spigot {
        private final PlayerImpl player;

        SpigotImpl(PlayerImpl player) {
            this.player = player;
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.chat.BaseComponent component) {
            this.player.sendMessage(net.md_5.bungee.api.chat.TextComponent.toLegacyText(component));
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.chat.BaseComponent... components) {
            this.player.sendMessage(net.md_5.bungee.api.chat.TextComponent.toLegacyText(components));
        }

        @Override
        public void sendMessage(java.util.UUID sender,
                net.md_5.bungee.api.chat.BaseComponent component) {
            this.sendMessage(component);
        }

        @Override
        public void sendMessage(java.util.UUID sender,
                net.md_5.bungee.api.chat.BaseComponent... components) {
            this.sendMessage(components);
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.ChatMessageType type,
                net.md_5.bungee.api.chat.BaseComponent component) {
            this.sendMessage(component);
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.ChatMessageType type,
                net.md_5.bungee.api.chat.BaseComponent... components) {
            this.sendMessage(components);
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.ChatMessageType type, java.util.UUID sender,
                net.md_5.bungee.api.chat.BaseComponent component) {
            this.sendMessage(component);
        }

        @Override
        public void sendMessage(net.md_5.bungee.api.ChatMessageType type, java.util.UUID sender,
                net.md_5.bungee.api.chat.BaseComponent... components) {
            this.sendMessage(components);
        }

        @Override
        public int getPing() {
            return 0;
        }

        @Override
        public java.net.InetSocketAddress getRawAddress() {
            return null;
        }

        @Override
        public void respawn() {
        }

        @Override
        public java.util.Set<org.bukkit.entity.Player> getHiddenPlayers() {
            return java.util.Set.of();
        }
    }

    /** `Player.getEquipment()`: ImageFrame и другие плагины. */
    public org.bukkit.inventory.EntityEquipment getEquipment() {
        return Stub.of(org.bukkit.inventory.EntityEquipment.class, new EquipmentImpl(this));
    }

    static final class EquipmentImpl {
        private final PlayerImpl player;

        EquipmentImpl(PlayerImpl player) {
            this.player = player;
        }

        private static void onlyMobs() {
            throw new IllegalArgumentException("Cannot set drop chance for non-Mob entity");
        }

        public float getBootsDropChance() { return 1; }
        public void setBootsDropChance(float chance) { onlyMobs(); }
        public float getChestplateDropChance() { return 1; }
        public void setChestplateDropChance(float chance) { onlyMobs(); }
        public float getHelmetDropChance() { return 1; }
        public void setHelmetDropChance(float chance) { onlyMobs(); }
        public float getItemInHandDropChance() { return 1; }
        public void setItemInHandDropChance(float chance) { onlyMobs(); }
        public float getItemInMainHandDropChance() { return 1; }
        public void setItemInMainHandDropChance(float chance) { onlyMobs(); }
        public float getItemInOffHandDropChance() { return 1; }
        public void setItemInOffHandDropChance(float chance) { onlyMobs(); }
        public float getLeggingsDropChance() { return 1; }
        public void setLeggingsDropChance(float chance) { onlyMobs(); }

        public org.bukkit.entity.Entity getHolder() {
            return this.player.api;
        }

        public org.bukkit.inventory.ItemStack getItemInHand() {
            return this.getItemInMainHand();
        }

        public void setItemInHand(org.bukkit.inventory.ItemStack item) {
            this.setItemInMainHand(item);
        }

        public org.bukkit.inventory.ItemStack[] getArmorContents() {
            return this.player.getInventory().getArmorContents();
        }

        public void setArmorContents(org.bukkit.inventory.ItemStack[] items) {
            this.player.getInventory().setArmorContents(items);
        }

        public void clear() {
            this.setItemInMainHand(null);
            this.setItemInOffHand(null);
            this.setArmorContents(null);
        }

        // Звук надевания (silent) мост не различает.
        public void setItem(org.bukkit.inventory.EquipmentSlot slot, org.bukkit.inventory.ItemStack item,
                boolean silent) {
            this.setItem(slot, item);
        }

        public void setItemInMainHand(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setItemInMainHand(item);
        }

        public void setItemInOffHand(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setItemInOffHand(item);
        }

        public void setHelmet(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setHelmet(item);
        }

        public void setChestplate(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setChestplate(item);
        }

        public void setLeggings(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setLeggings(item);
        }

        public void setBoots(org.bukkit.inventory.ItemStack item, boolean silent) {
            this.setBoots(item);
        }

        // Шансы выпадения у игрока не бывают (CraftInventory бросает так же).
        public float getDropChance(org.bukkit.inventory.EquipmentSlot slot) {
            return 1f;
        }

        public void setDropChance(org.bukkit.inventory.EquipmentSlot slot, float chance) {
            throw new UnsupportedOperationException("Cannot set drop chance for players");
        }

        public org.bukkit.inventory.ItemStack getItemInMainHand() {
            return this.player.getInventory().getItemInMainHand();
        }

        public void setItemInMainHand(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setItemInMainHand(item);
        }

        public org.bukkit.inventory.ItemStack getItemInOffHand() {
            return this.player.getInventory().getItemInOffHand();
        }

        public void setItemInOffHand(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setItemInOffHand(item);
        }

        public org.bukkit.inventory.ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot) {
            return switch (slot) {
                case HAND -> this.getItemInMainHand();
                case OFF_HAND -> this.getItemInOffHand();
                case HEAD -> this.player.getInventory().getHelmet();
                case CHEST -> this.player.getInventory().getChestplate();
                case LEGS -> this.player.getInventory().getLeggings();
                case FEET -> this.player.getInventory().getBoots();
                default -> null;
            };
        }

        public void setItem(org.bukkit.inventory.EquipmentSlot slot,
                org.bukkit.inventory.ItemStack item) {
            switch (slot) {
                case HAND -> this.setItemInMainHand(item);
                case OFF_HAND -> this.setItemInOffHand(item);
                case HEAD -> this.player.getInventory().setHelmet(item);
                case CHEST -> this.player.getInventory().setChestplate(item);
                case LEGS -> this.player.getInventory().setLeggings(item);
                case FEET -> this.player.getInventory().setBoots(item);
                default -> {
                }
            }
        }

        public org.bukkit.inventory.ItemStack getHelmet() {
            return this.player.getInventory().getHelmet();
        }

        public void setHelmet(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setHelmet(item);
        }

        public org.bukkit.inventory.ItemStack getChestplate() {
            return this.player.getInventory().getChestplate();
        }

        public void setChestplate(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setChestplate(item);
        }

        public org.bukkit.inventory.ItemStack getLeggings() {
            return this.player.getInventory().getLeggings();
        }

        public void setLeggings(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setLeggings(item);
        }

        public org.bukkit.inventory.ItemStack getBoots() {
            return this.player.getInventory().getBoots();
        }

        public void setBoots(org.bukkit.inventory.ItemStack item) {
            this.player.getInventory().setBoots(item);
        }
    }

    /** Открытое окно плагина (null — своё окно игрока или окно блока). */
    private volatile ViewImpl openView;
    private volatile PluginInventory openInv;
    /** id окна Rust для ванильного контейнера; -1 — окно плагина/закрыто. */
    private volatile int openWindowId = -1;

    /** Окна, которые плагин уже закрыл, а Rust ещё нет: номер → сколько раз. */
    private final java.util.concurrent.ConcurrentHashMap<Integer, Integer> leaving =
            new java.util.concurrent.ConcurrentHashMap<>();
    private volatile org.bukkit.event.inventory.InventoryCloseEvent.Reason closeReason;
    private boolean closing;
    private int stations;
    private Component openTitle;

    static PlayerImpl of(org.bukkit.entity.HumanEntity who) {
        PlayerImpl p = Bridge.server.onlineImpl(who.getUniqueId());
        if (p == null) {
            throw new IllegalArgumentException("Player " + who.getName() + " is offline");
        }
        return p;
    }

    boolean leaving(int window) { return leaving.containsKey(window); }

    private static final org.bukkit.event.inventory.InventoryCloseEvent.Reason OPEN_NEW =
            org.bukkit.event.inventory.InventoryCloseEvent.Reason.OPEN_NEW;

    /**
     * {@code closeContainer} сразу, в вызове плагина: событие, снятие
     * зрителя, вид — снова свой инвентарь. Окно у клиента закроет Rust.
     */
    void closeLocal(org.bukkit.event.inventory.InventoryCloseEvent.Reason reason) {
        ViewImpl v = openView;
        if (v == null || closing) {
            return;
        }
        PluginInventory pi = openInv;
        int window = pi != null ? pi.id : openWindowId;
        var why = closeReason != null ? closeReason : reason;
        closeReason = null;
        closing = true;
        try {
            server.api.getPluginManager().callEvent(
                    new org.bukkit.event.inventory.InventoryCloseEvent(v.api, why));
        } finally {
            closing = false;
        }
        leaving.merge(window, 1, Integer::sum);
        openView = null;
        openInv = null;
        openWindowId = -1;
        if (pi != null) {
            pi.viewers.remove(api);
        }
    }

    public org.bukkit.inventory.InventoryView openInventory(org.bukkit.inventory.Inventory inv) {
        if (isDead()) {
            return null;
        }
        PluginInventory pi;
        switch (Stub.impl(inv)) {
            case PluginInventory own -> pi = own;
            case InventoryImpl items -> {
                pi = PluginInventory.of(of(items.getHolder()));
                inv = pi.api;
            }
            case ContainerInventory block -> {
                return openBlock(inv, block);
            }
            case null, default ->
                    throw new UnsupportedOperationException("chunkwake: openInventory " + inv.getType());
        }
        return show(pi, new ViewImpl(this, inv, pi.type, pi.title));
    }

    private org.bukkit.inventory.InventoryView show(PluginInventory pi, ViewImpl view) {
        closeLocal(OPEN_NEW);
        var e = new org.bukkit.event.inventory.InventoryOpenEvent(view.api);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled()) {
            // Прежнее окно Paper закрывает до события: клиент видит свой инвентарь.
            control("closewin");
            return null;
        }
        Component title = e.titleOverride() != null ? e.titleOverride() : view.title();
        openView = view;
        openInv = pi;
        openWindowId = -1;
        pi.viewers.add(api);
        control("open " + pi.id + " " + GsonComponentSerializer.gson().serialize(title));
        return view.api;
    }

    /** {@code openInventory(InventoryView)}: вид из {@code MenuType} или уже показанный. */
    public void openInventory(org.bukkit.inventory.InventoryView view) {
        if (!api.equals(view.getPlayer())) {
            throw new IllegalArgumentException("InventoryView must belong to the opening player");
        }
        if (Stub.impl(view) instanceof ViewImpl v) {
            if (v.opener != null) {
                v.opener.run();
                return;
            }
            if (Stub.impl(v.getTopInventory()) instanceof PluginInventory pi && !isDead()) {
                show(pi, v);
                return;
            }
        }
        openInventory(view.getTopInventory());
    }

    /** Окно станка или контейнера, которое открыл плагин; {@code null} — отменено. */
    private org.bukkit.inventory.InventoryView station(String kind, org.bukkit.event.inventory.InventoryType type,
            org.bukkit.Location at, Component title, ItemStack[] items, org.bukkit.inventory.Merchant merchant, int trader) {
        if (isDead()) {
            return null;
        }
        closeLocal(OPEN_NEW);
        int id = 101 + stations++ % 100;
        String place = at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ();
        StringBuilder arg = new StringBuilder(type.name()).append(' ').append(id).append(' ').append(items.length)
                .append(' ').append(place).append(' ')
                .append(kind.equals("BLOCK") ? at.getBlock().getType().getKey() : "minecraft:air");
        for (ItemStack item : items) {
            String line = StackImpl.line(item);
            arg.append('\n').append(line == null ? "-" : line);
        }
        arg.append('\n').append(GsonComponentSerializer.gson().serialize(title));
        if (inventoryOpened(arg.toString()).equals("c")) {
            control("closewin");
            return null;
        }
        ViewImpl v = openView;
        if (merchant != null) {
            v.merchant = merchant;
            v.blockTop.merchant = merchant;
        }
        String name = GsonComponentSerializer.gson().serialize(openTitle);
        control(merchant == null ? "station " + id + " " + kind + " " + place + " " + name
                : "merchant " + id + " " + trader + " 1 " + name);
        return v.api;
    }

    private org.bukkit.inventory.InventoryView openBlock(org.bukkit.inventory.Inventory inv, ContainerInventory block) {
        Component title = Component.translatable(switch (inv.getType()) {
            case CHEST -> inv.getSize() == 54 ? "container.chestDouble" : "container.chest";
            case SHULKER_BOX -> "container.shulkerBox";
            case ENDER_CHEST -> "container.enderchest";
            case BLAST_FURNACE -> "container.blast_furnace";
            default -> "container." + inv.getType().name().toLowerCase(java.util.Locale.ROOT);
        });
        if (block.block.getState() instanceof org.bukkit.Nameable named && named.customName() != null) {
            title = named.customName();
        }
        return station("BLOCK", inv.getType(), block.block.getLocation(), title, inv.getContents(), null, 0);
    }

    /** Заголовок окна у самого блока ({@code CONTAINER_TITLE}). */
    static Component stationTitle(org.bukkit.event.inventory.InventoryType type) {
        return switch (type) {
            case WORKBENCH -> Component.translatable("container.crafting");
            case ENCHANTING -> Component.translatable("container.enchant");
            case ANVIL -> Component.translatable("container.repair");
            case GRINDSTONE -> Component.translatable("container.grindstone_title");
            case LOOM -> Component.translatable("container.loom");
            case SMITHING -> Component.translatable("container.upgrade");
            case STONECUTTER -> Component.translatable("container.stonecutter");
            case CARTOGRAPHY -> Component.translatable("container.cartography_table");
            default -> type.defaultTitle();
        };
    }

    /** {@code openWorkbench}, {@code openAnvil}…: {@code force} — без самого блока. */
    org.bukkit.inventory.InventoryView openStation(org.bukkit.event.inventory.InventoryType type, org.bukkit.Location at,
            boolean force, Component title) {
        org.bukkit.Location place = at == null ? getLocation() : at;
        if (!force && place.getBlock().getType() != switch (type) {
            case WORKBENCH -> org.bukkit.Material.CRAFTING_TABLE;
            case ENCHANTING -> org.bukkit.Material.ENCHANTING_TABLE;
            case CARTOGRAPHY -> org.bukkit.Material.CARTOGRAPHY_TABLE;
            case SMITHING -> org.bukkit.Material.SMITHING_TABLE;
            default -> org.bukkit.Material.valueOf(type.name());
        }) {
            return null;
        }
        return station(type.name(), type, place, title != null ? title : stationTitle(type),
                new ItemStack[type.getDefaultSize()], null, 0);
    }

    public org.bukkit.inventory.InventoryView openWorkbench(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.WORKBENCH, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openEnchanting(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.ENCHANTING, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openAnvil(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.ANVIL, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openCartographyTable(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.CARTOGRAPHY, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openGrindstone(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.GRINDSTONE, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openLoom(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.LOOM, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openSmithingTable(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.SMITHING, at, force, null);
    }
    public org.bukkit.inventory.InventoryView openStonecutter(org.bukkit.Location at, boolean force) {
        return openStation(org.bukkit.event.inventory.InventoryType.STONECUTTER, at, force, null);
    }

    public org.bukkit.inventory.InventoryView openMerchant(org.bukkit.inventory.Merchant merchant, boolean force) {
        if (merchant == null) {
            throw new NullPointerException("merchant cannot be null");
        }
        if (merchant.isTrading()) {
            if (!force) {
                return null;
            }
            merchant.getTrader().closeInventory();
        }
        return openMerchant(merchant, null);
    }

    org.bukkit.inventory.InventoryView openMerchant(org.bukkit.inventory.Merchant merchant, Component title) {
        int id;
        if (Stub.impl(merchant) instanceof VirtualMerchant own) {
            id = own.id;
            title = title != null ? title : own.title;
        } else if (merchant instanceof org.bukkit.entity.AbstractVillager villager) {
            id = villager.getEntityId();
            title = title != null ? title : villager.customName() != null ? villager.customName() : villager.name();
        } else {
            throw new IllegalArgumentException("Can't open merchant " + merchant);
        }
        return station("MERCHANT", org.bukkit.event.inventory.InventoryType.MERCHANT, getLocation(), title,
                new ItemStack[3], merchant, id);
    }

    public org.bukkit.inventory.InventoryView getOpenInventory() {
        ViewImpl v = openView;
        return v != null ? v.api : craftingView().api;
    }

    ViewImpl craftingView() {
        return new ViewImpl(this, ViewImpl.blockTop(this, org.bukkit.event.inventory.InventoryType.CRAFTING, 5),
                org.bukkit.event.inventory.InventoryType.CRAFTING, Component.translatable("container.crafting"));
    }

    /** Вид для события клика: открытое окно плагина, если клик в нём. */
    ViewImpl viewFor(int windowId) {
        ViewImpl v = openView;
        if (v == null) {
            return null;
        }
        PluginInventory pi = openInv;
        if (pi != null) {
            return pi.id == windowId ? v : null;
        }
        return openWindowId == windowId ? v : null;
    }

    /** Ванильный контейнер открыт: {@code InventoryOpenEvent} до open_screen. */
    String inventoryOpened(String arg) {
        String[] lines = arg.split("\n", -1);
        String[] f = lines[0].split(" ");
        if (f.length < 4) {
            return "c";
        }
        org.bukkit.event.inventory.InventoryType type;
        int id, size, x = 0, y = 0, z = 0;
        String holder = "";
        try {
            type = org.bukkit.event.inventory.InventoryType.valueOf(f[0]);
            id = Integer.parseInt(f[1]);
            size = Math.max(0, Integer.parseInt(f[2]));
            if (f.length >= 7) {
                x = Integer.parseInt(f[3]);
                y = Integer.parseInt(f[4]);
                z = Integer.parseInt(f[5]);
                holder = f[6];
            }
        } catch (RuntimeException e) {
            return "c";
        }
        String[] before = new String[size];
        ItemStack[] items = new ItemStack[size];
        for (int i = 0; i < size; i++) {
            String line = lines.length > 1 + i ? lines[1 + i] : "-";
            before[i] = line;
            items[i] = "-".equals(line) ? null : StackImpl.parse(line);
        }
        int titleIndex = 1 + size;
        String titleText = titleIndex < lines.length
                ? String.join("\n", java.util.Arrays.copyOfRange(lines, titleIndex, lines.length))
                : "{}";
        Component title;
        try {
            title = GsonComponentSerializer.gson().deserialize(titleText);
        } catch (RuntimeException e) {
            title = Component.translatable("container." + type.name().toLowerCase(java.util.Locale.ROOT));
        }
        org.bukkit.Location location = null;
        if (type != org.bukkit.event.inventory.InventoryType.CRAFTING) {
            try {
                location = new org.bukkit.Location(api.getWorld(), x, y, z);
            } catch (RuntimeException ignored) {
                // Мир мог быть выгружен: позиция необязательна.
            }
        }
        ViewImpl.BlockTop top = new ViewImpl.BlockTop(this, type, items, location, holder);
        ViewImpl view = new ViewImpl(this, ViewImpl.blockTop(top), type, title, top);
        var event = new org.bukkit.event.inventory.InventoryOpenEvent(view.api);
        server.api.getPluginManager().callEvent(event);
        if (event.isCancelled()) {
            return "c";
        }
        openTitle = event.titleOverride() != null ? event.titleOverride() : title;
        openView = view;
        openInv = null;
        openWindowId = id;
        // Плагин (ChestSort) мог переставить предметы: отдаём Rust только изменения.
        StringBuilder out = new StringBuilder("k");
        if (event.titleOverride() != null) {
            out.append("\nt ").append(GsonComponentSerializer.gson().serialize(event.titleOverride()));
        }
        for (int i = 0; i < size; i++) {
            String after = StackImpl.line(items[i]);
            if (after == null) {
                after = "-";
            }
            if (!after.equals(before[i])) {
                out.append('\n').append(i).append(' ').append(after);
            }
        }
        return out.toString();
    }

    public void closeInventory() {
        closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason.PLUGIN);
    }

    public void closeInventory(org.bukkit.event.inventory.InventoryCloseEvent.Reason reason) {
        if (closing) {
            return;
        }
        ViewImpl v = openView;
        if (v != null && v.blockTop != null && v.blockTop.getLocation() != null
                && !v.blockTop.isStation()) {
            // Содержимое контейнера знает Rust: событие придёт от него, с той же причиной.
            closeReason = reason;
        } else {
            closeLocal(reason);
        }
        control("closewin");
    }

    /** Rust закрыл окно плагина {@code id}: событие и сброс вида. */
    String inventoryClosed(String arg) {
        String[] lines = arg.split("\n", -1);
        int id;
        try {
            id = Integer.parseInt(lines[0].trim().split(" ")[0]);
        } catch (RuntimeException e) {
            return "k";
        }
        if (leaving.computeIfPresent(id, (k, n) -> n > 1 ? n - 1 : 0) != null) {
            leaving.remove(id, 0);
            return "k";
        }
        var reason = closeReason;
        closeReason = null;
        if (reason == null) {
            String[] head = lines[0].trim().split(" ");
            reason = head.length > 1 ? org.bukkit.event.inventory.InventoryCloseEvent.Reason.valueOf(head[1])
                    : org.bukkit.event.inventory.InventoryCloseEvent.Reason.UNKNOWN;
        }
        ViewImpl v = openView;
        if (v == null) {
            return "k";
        }
        PluginInventory pi = openInv;
        int current = pi != null ? pi.id : openWindowId;
        if (current != id) {
            return "k";
        }
        StringBuilder out = new StringBuilder("k");
        if (pi == null && v.blockTop != null) {
            ViewImpl.BlockTop top = v.blockTop;
            String[] before = new String[top.size()];
            for (int i = 0; i < before.length; i++) {
                before[i] = i + 1 < lines.length ? lines[i + 1] : "-";
                top.setLine(i, before[i]);
            }
            server.api.getPluginManager()
                    .callEvent(new org.bukkit.event.inventory.InventoryCloseEvent(v.api, reason));
            // ChestSort по умолчанию сортирует на close: возвращаем правки в Rust.
            for (int i = 0; i < before.length; i++) {
                String after = top.line(i);
                if (!after.equals(before[i])) {
                    out.append('\n').append(i).append(' ').append(after);
                }
            }
        } else {
            server.api.getPluginManager()
                    .callEvent(new org.bukkit.event.inventory.InventoryCloseEvent(v.api, reason));
        }
        openView = null;
        openInv = null;
        openWindowId = -1;
        if (pi != null) {
            pi.viewers.remove(api);
        }
        return out.toString();
    }
    private final SlotMirrors cursorMirror = new SlotMirrors(1, new SlotMirrors.Port() {
        @Override public String read(int slot) { return state().contents().cursor(); }
        @Override public void write(int slot, String line) { control("cursor " + line); }
    });

    public ItemStack getItemOnCursor() {
        ItemStack stack = cursorMirror.get(0, state().contents().cursor());
        return stack == null ? new StackImpl(org.bukkit.Material.AIR, 0) : stack;
    }

    public void setItemOnCursor(ItemStack item) {
        String line = StackImpl.line(item);
        cursorMirror.detach(0);
        control("cursor " + (line == null ? "-" : line));
    }

    public double getHealth() { return (float) state().health(); }
    public double getMaxHealth() { return (float) state().maxHealth(); }

    public void setMaxHealth(double health) {
        var max = api.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH);
        max.setBaseValue(health);
        if (getHealth() > health) {
            setHealth(health);
        }
    }

    public void resetMaxHealth() {
        setMaxHealth(api.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH).getDefaultValue());
    }

    /** Как {@code CraftLivingEntity.setHealth}: 0..max, 0 — смерть. */
    public void setHealth(double health) {
        health = (float) health;
        if (health < 0 || health > getMaxHealth()) {
            throw new IllegalArgumentException("Health value (" + health + ") must be between 0 and " + getMaxHealth());
        }
        control("health " + (float) health);
    }

    // --- эффекты (как CraftLivingEntity: событие с причиной PLUGIN) ---

    public Collection<org.bukkit.potion.PotionEffect> getActivePotionEffects() { return state().effects(); }

    public org.bukkit.potion.PotionEffect getPotionEffect(org.bukkit.potion.PotionEffectType type) {
        for (var e : state().effects()) {
            if (e.getType().equals(type)) {
                return e;
            }
        }
        return null;
    }

    public boolean hasPotionEffect(org.bukkit.potion.PotionEffectType type) { return getPotionEffect(type) != null; }

    public boolean addPotionEffect(org.bukkit.potion.PotionEffect effect) {
        return addPotionEffect(effect, false);
    }

    public boolean addPotionEffect(org.bukkit.potion.PotionEffect effect, boolean force) {
        if (!online || isDead() || effect == null) {
            return false;
        }
        var old = getPotionEffect(effect.getType());
        // `MobEffectInstance.update`: слабее или короче — не применяется, если не force.
        boolean longer = old != null && !old.isInfinite() && (effect.isInfinite() || effect.getDuration() > old.getDuration());
        if (!force && old != null && !(effect.getAmplifier() > old.getAmplifier()
                || (effect.getAmplifier() == old.getAmplifier() && longer))) {
            return false;
        }
        var action = old == null ? org.bukkit.event.entity.EntityPotionEffectEvent.Action.ADDED
                : org.bukkit.event.entity.EntityPotionEffectEvent.Action.CHANGED;
        var e = new org.bukkit.event.entity.EntityPotionEffectEvent(api, old, effect, null,
                org.bukkit.event.entity.EntityPotionEffectEvent.Cause.PLUGIN, action, true);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled()) {
            return false;
        }
        var t = effect.getType().getKey();
        return Bridge.playerControl(id, "effect " + t + " " + Math.max(0, Math.min(255, effect.getAmplifier())) + " "
                + (effect.isInfinite() ? -1 : Math.max(1, effect.getDuration())) + " "
                + (effect.hasParticles() ? 1 : 0) + " " + (effect.isAmbient() ? 1 : 0) + " "
                + (effect.hasIcon() ? 1 : 0) + " " + (force ? 1 : 0));
    }

    public boolean addPotionEffects(Collection<org.bukkit.potion.PotionEffect> effects) {
        boolean all = true;
        for (var e : effects) {
            all &= addPotionEffect(e);
        }
        return all;
    }

    public void removePotionEffect(org.bukkit.potion.PotionEffectType type) {
        var old = getPotionEffect(type);
        if (old == null || !online) {
            return;
        }
        var e = new org.bukkit.event.entity.EntityPotionEffectEvent(api, old, null, null,
                org.bukkit.event.entity.EntityPotionEffectEvent.Cause.PLUGIN,
                org.bukkit.event.entity.EntityPotionEffectEvent.Action.REMOVED, false);
        server.api.getPluginManager().callEvent(e);
        if (!e.isCancelled()) {
            control("uneffect " + type.getKey());
        }
    }

    public boolean clearActivePotionEffects() {
        var all = new ArrayList<>(state().effects());
        if (all.isEmpty() || !online) {
            return false;
        }
        var e = new org.bukkit.event.entity.EntityPotionEffectEvent(api, null, null, null,
                org.bukkit.event.entity.EntityPotionEffectEvent.Cause.PLUGIN,
                org.bukkit.event.entity.EntityPotionEffectEvent.Action.CLEARED, false);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled()) {
            return false;
        }
        control("uneffect *");
        return true;
    }

    public int getFoodLevel() { return state().food(); }
    public void setFoodLevel(int food) { control("food " + food); }

    // --- опыт (`Player.giveExperiencePoints` и соседи — в Rust) ---
    public int getLevel() { return state().level(); }
    public void setLevel(int level) {
        if (level < 0) throw new IllegalArgumentException("Level cannot be negative");
        control("xp level " + level);
    }
    public float getExp() { return state().exp(); }
    public void setExp(float exp) {
        if (exp < 0 || exp > 1) throw new IllegalArgumentException("Experience progress must be between 0.0 and 1.0");
        control("xp progress " + exp);
    }
    public int getTotalExperience() { return state().totalExp(); }
    public void setTotalExperience(int exp) {
        if (exp < 0) throw new IllegalArgumentException("Total experience points must not be negative");
        control("xp total " + exp);
    }
    public void giveExp(int amount) { control("xp points " + amount); }
    public void giveExp(int amount, boolean applyMending) { giveExp(amount); }
    public int applyMending(int amount) { return amount; }
    public void giveExpLevels(int levels) { control("xp levels " + levels); }
    /** {@code getXpNeededForNextLevel}. */
    public int getExpToLevel() {
        int level = getLevel();
        return level >= 30 ? 112 + (level - 30) * 9 : level >= 15 ? 37 + (level - 15) * 5 : 7 + level * 2;
    }
    public int getExperiencePointsNeededForNextLevel() { return getExpToLevel(); }
    /** Как {@code CraftPlayer.calculateTotalExperiencePoints}: очки уровней плюс полоска. */
    public int calculateTotalExperiencePoints() {
        int level = getLevel();
        int points = level <= 16 ? level * level + 6 * level
                : level <= 31 ? (int) (2.5 * level * level - 40.5 * level + 360)
                : (int) (4.5 * level * level - 162.5 * level + 2220);
        return points + Math.round(getExp() * getExpToLevel());
    }
    public float getSaturation() { return state().saturation(); }
    public void setSaturation(float s) { control("saturation " + s); }
    public float getExhaustion() { return state().exhaustion(); }
    public void setExhaustion(float e) { control("exhaustion " + e); }
    public boolean isDead() { return getHealth() <= 0; }

    // --- физика и поза из снимка сессии (`live::Extra`) ---

    private void var(String name, Object value) { control("var " + name + " " + value); }
    private int flags() { return state().num(29, 0); }

    public boolean isOnGround() { return state().num(16, 1) == 1; }
    public int getFireTicks() { return state().num(17, 0); }
    public void setFireTicks(int ticks) { var("fire", Math.max(0, ticks)); }
    public int getMaxFireTicks() { return 20; }
    public int getRemainingAir() { return state().num(18, 300); }
    public void setRemainingAir(int ticks) { var("air", ticks); }
    public int getFreezeTicks() { return state().num(19, 0); }
    public void setFreezeTicks(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("Ticks (" + ticks + ") cannot be less than 0");
        }
        var("freeze", ticks);
    }
    public int getMaxFreezeTicks() { return 140; }
    public boolean isFrozen() { return getFreezeTicks() >= getMaxFreezeTicks(); }
    public float getFallDistance() { return state().real(20); }
    public void setFallDistance(float distance) { var("fall", distance); }
    public double getAbsorptionAmount() { return state().real(21); }
    public void setAbsorptionAmount(double amount) {
        if (!(amount >= 0) || Double.isInfinite(amount)) {
            throw new IllegalArgumentException("Absorption value (" + amount + ") must be between 0 and finite");
        }
        var("absorption", (float) amount);
    }
    public int getNoDamageTicks() { return state().num(22, 0); }
    public void setNoDamageTicks(int ticks) { var("nodamage", ticks); }
    public double getLastDamage() { return state().real(23); }
    public void setLastDamage(double damage) { var("lastdamage", (float) damage); }
    public boolean isGliding() { return state().num(24, 0) == 1; }
    public void setGliding(boolean gliding) { var("gliding", gliding ? 1 : 0); }
    public boolean isSprinting() { return state().num(30, 0) == 1; }
    public boolean isSleeping() { return state().num(25, -1) >= 0; }
    public int getSleepTicks() { return Math.max(0, state().num(25, -1)); }
    public boolean isDeeplySleeping() { return isSleeping() && getSleepTicks() >= 100; }
    public org.bukkit.Location getBedLocation() {
        if (!isSleeping()) {
            throw new IllegalStateException("Not sleeping");
        }
        String[] p = state().more(26, "0,0,0").split(",");
        return new org.bukkit.Location(getWorld(), Integer.parseInt(p[0]), Integer.parseInt(p[1]),
                Integer.parseInt(p[2]));
    }
    public int getClientViewDistance() { return state().num(27, 10); }
    public int getEntityId() { return state().num(28, 0); }

    public boolean isInvulnerable() { return (flags() & 1) != 0; }
    public void setInvulnerable(boolean value) { var("invulnerable", value ? 1 : 0); }
    public boolean isGlowing() {
        return (flags() & 0x40) != 0 || hasPotionEffect(org.bukkit.potion.PotionEffectType.GLOWING);
    }
    public void setGlowing(boolean value) { var("glowing", value ? 1 : 0); }
    public boolean isInvisible() {
        return (flags() & 0x20) != 0 || hasPotionEffect(org.bukkit.potion.PotionEffectType.INVISIBILITY);
    }
    public void setInvisible(boolean value) { var("invisible", value ? 1 : 0); }
    public boolean isPersistent() { return true; }
    public boolean isValid() { return online && !isDead(); }
    public boolean isInWorld() { return true; }

    public boolean isSwimming() {
        return (flags() & 0x10) != 0 || getPose() == org.bukkit.entity.Pose.SWIMMING;
    }

    public org.bukkit.entity.Pose getPose() {
        if (isDead()) {
            return org.bukkit.entity.Pose.DYING;
        }
        return org.bukkit.entity.Pose.values()[state().num(32, 0)];
    }

    /** Ширина, высота и глаза ({@code Avatar.POSES}). */
    private double[] dimensions(org.bukkit.entity.Pose pose) {
        return switch (pose) {
            case SLEEPING -> new double[] {0.2, 0.2, 0.2};
            case DYING -> new double[] {0.2, 0.2, 1.62};
            case SNEAKING -> new double[] {0.6, 1.5, 1.27};
            case FALL_FLYING, SWIMMING, SPIN_ATTACK -> new double[] {0.6, 0.6, 0.4};
            default -> new double[] {0.6, 1.8, 1.62};
        };
    }

    public double getWidth() { return dimensions(getPose())[0]; }
    public double getHeight() { return dimensions(getPose())[1]; }
    public double getEyeHeight() { return dimensions(getPose())[2]; }
    public double getEyeHeight(boolean ignorePose) {
        return ignorePose ? 1.62 : getEyeHeight();
    }

    public org.bukkit.util.BoundingBox getBoundingBox() {
        double[] size = dimensions(getPose());
        State s = state();
        double half = size[0] / 2;
        return new org.bukkit.util.BoundingBox(s.x() - half, s.y(), s.z() - half,
                s.x() + half, s.y() + size[1], s.z() + half);
    }

    public double getX() { return state().x(); }
    public double getY() { return state().y(); }
    public double getZ() { return state().z(); }
    public float getYaw() { return state().yaw(); }
    public float getPitch() { return state().pitch(); }

    public org.bukkit.Location getLocation(org.bukkit.Location into) {
        if (into == null) {
            return null;
        }
        State s = state();
        into.setWorld(getWorld());
        into.set(s.x(), s.y(), s.z());
        into.setRotation(s.yaw(), s.pitch());
        return into;
    }

    public org.bukkit.block.BlockFace getFacing() {
        float yaw = getYaw();
        return switch (Math.floorMod((int) Math.floor(yaw / 90.0 + 0.5), 4)) {
            case 0 -> org.bukkit.block.BlockFace.SOUTH;
            case 1 -> org.bukkit.block.BlockFace.WEST;
            case 2 -> org.bukkit.block.BlockFace.NORTH;
            default -> org.bukkit.block.BlockFace.EAST;
        };
    }

    private Material feetType(int dy) {
        State s = state();
        return getWorld().getBlockAt((int) Math.floor(s.x()), (int) Math.floor(s.y()) + dy,
                (int) Math.floor(s.z())).getType();
    }

    /** {@code LivingEntity.onClimbable}: лестницы, лианы, подмостки. */
    public boolean isClimbing() {
        if (getGameMode() == GameMode.SPECTATOR) {
            return false;
        }
        return org.bukkit.Tag.CLIMBABLE.isTagged(feetType(0));
    }

    public boolean isInPowderedSnow() {
        return feetType(0) == Material.POWDER_SNOW || feetType(1) == Material.POWDER_SNOW;
    }

    public boolean isInRain() {
        WorldImpl world = WorldImpl.of(getWorld());
        if (world == null || !world.api.hasStorm()) {
            return false;
        }
        org.bukkit.Location at = getLocation();
        return at.getBlockY() + 1 >= world.api.getHighestBlockYAt(at.getBlockX(), at.getBlockZ(),
                org.bukkit.HeightMap.MOTION_BLOCKING)
                && at.getBlock().getTemperature() >= 0.15 && at.getBlock().getHumidity() > 0;
    }

    public boolean isInWaterOrRain() { return isInWater() || isInRain(); }
    public boolean isInWaterOrBubbleColumn() { return isInWater() || feetType(0) == Material.BUBBLE_COLUMN; }
    public boolean isInBubbleColumn() { return feetType(0) == Material.BUBBLE_COLUMN; }
    public boolean isInWaterOrRainOrBubbleColumn() { return isInWaterOrBubbleColumn() || isInRain(); }

    public void damage(double amount) { damage(amount, (org.bukkit.entity.Entity) null); }

    public void damage(double amount, org.bukkit.entity.Entity source) {
        if (!(amount >= 0)) {
            throw new IllegalArgumentException("amount must be greater than or equal to zero");
        }
        control("damage " + (float) amount + DamageEvents.blame(source));
    }

    public void damage(double amount, org.bukkit.damage.DamageSource source) {
        if (!(amount >= 0)) {
            throw new IllegalArgumentException("amount must be greater than or equal to zero");
        }
        control("damage " + (float) amount + DamageEvents.blame(source));
    }


    // --- связи, метки, анимации (`ent <uuid> …`) ---

    private String ent(String op) {
        return Bridge.world("ent " + id + " " + op);
    }

    /** Транспорт (первая строка) и пассажиры, токены событий. */
    private List<org.bukkit.entity.Entity> links() {
        String[] tokens = ent("links").split("\n");
        var ctx = new EventTable.Ctx(server, id, WorldImpl.of(getWorld()), "");
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (String token : tokens) {
            out.add(ctx.entity(token));
        }
        return out;
    }

    public org.bukkit.entity.Entity getVehicle() {
        List<org.bukkit.entity.Entity> links = links();
        return links.isEmpty() ? null : links.get(0);
    }

    public boolean isInsideVehicle() { return getVehicle() != null; }

    public List<org.bukkit.entity.Entity> getPassengers() {
        List<org.bukkit.entity.Entity> links = links();
        List<org.bukkit.entity.Entity> out = new ArrayList<>();
        for (int i = 1; i < links.size(); i++) {
            if (links.get(i) != null) {
                out.add(links.get(i));
            }
        }
        return out;
    }

    public org.bukkit.entity.Entity getPassenger() {
        List<org.bukkit.entity.Entity> all = getPassengers();
        return all.isEmpty() ? null : all.get(0);
    }

    public boolean isEmpty() { return getPassengers().isEmpty(); }

    public boolean addPassenger(org.bukkit.entity.Entity passenger) {
        if (passenger == null) {
            throw new IllegalArgumentException("passenger cannot be null");
        }
        return Bridge.world("ent " + passenger.getUniqueId() + " mount " + id).equals("1");
    }

    public boolean setPassenger(org.bukkit.entity.Entity passenger) {
        eject();
        return passenger != null && addPassenger(passenger);
    }

    public boolean removePassenger(org.bukkit.entity.Entity passenger) {
        for (var p : getPassengers()) {
            if (p.getUniqueId().equals(passenger.getUniqueId())) {
                return Bridge.world("ent " + passenger.getUniqueId() + " dismount").equals("1");
            }
        }
        return false;
    }

    public boolean eject() {
        boolean any = false;
        for (var p : getPassengers()) {
            any |= Bridge.world("ent " + p.getUniqueId() + " dismount").equals("1");
        }
        return any;
    }

    public boolean leaveVehicle() { return ent("dismount").equals("1"); }

    public java.util.Set<String> getScoreboardTags() {
        String reply = ent("tags");
        java.util.Set<String> out = new java.util.LinkedHashSet<>();
        if (!reply.isEmpty()) {
            java.util.Collections.addAll(out, reply.split("\n"));
        }
        return java.util.Collections.unmodifiableSet(out);
    }

    public boolean addScoreboardTag(String tag) { return ent("addtag " + tag).equals("1"); }
    public boolean removeScoreboardTag(String tag) { return ent("deltag " + tag).equals("1"); }

    // --- снаряды (ProjectileSource) ---

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type) {
        return launchProjectile(type, null, null);
    }

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type,
            org.bukkit.util.Vector velocity) {
        return launchProjectile(type, velocity, null);
    }

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type,
            org.bukkit.util.Vector velocity, java.util.function.Consumer<? super T> init) {
        return Projectiles.launch(api, type, velocity, init);
    }

    public org.bukkit.event.entity.EntityDamageEvent getLastDamageCause() {
        return DamageEvents.last(api.getUniqueId());
    }

    public void setLastDamageCause(org.bukkit.event.entity.EntityDamageEvent event) {
        DamageEvents.remember(api.getUniqueId(), event);
    }

    // --- предмет в деле (LivingEntity.getUseItem) ---

    /** {@code слот тики блокирует} или {@code null}. */
    private String[] using() {
        String r = online ? Bridge.world("player " + api.getUniqueId() + " using").trim() : "";
        return r.isEmpty() ? null : r.split(" ");
    }

    public boolean isHandRaised() { return using() != null; }
    public boolean hasActiveItem() { return using() != null; }

    public boolean isBlocking() {
        String[] u = using();
        return u != null && u[2].equals("1");
    }

    public org.bukkit.inventory.EquipmentSlot getActiveItemHand() {
        String[] u = using();
        return u != null && u[0].equals("45") ? org.bukkit.inventory.EquipmentSlot.OFF_HAND
                : org.bukkit.inventory.EquipmentSlot.HAND;
    }
    public org.bukkit.inventory.EquipmentSlot getHandRaised() { return getActiveItemHand(); }

    public org.bukkit.inventory.ItemStack getActiveItem() {
        String[] u = using();
        if (u == null) {
            return org.bukkit.inventory.ItemStack.empty();
        }
        var inv = api.getInventory();
        return u[0].equals("45") ? inv.getItemInOffHand() : inv.getItemInMainHand();
    }
    public org.bukkit.inventory.ItemStack getItemInUse() {
        String[] u = using();
        return u == null ? null : getActiveItem();
    }

    public int getActiveItemUsedTime() {
        String[] u = using();
        return u == null ? 0 : Integer.parseInt(u[1]);
    }
    public int getActiveItemRemainingTime() {
        String[] u = using();
        return u == null ? 0 : Math.max(0, getActiveItem().getMaxItemUseDuration(api) - Integer.parseInt(u[1]));
    }
    public int getItemInUseTicks() { return getActiveItemRemainingTime(); }
    public int getItemUseRemainingTime() { return getActiveItemRemainingTime(); }

    // --- сундук Края ---

    private volatile PluginInventory ender;

    public org.bukkit.inventory.Inventory getEnderChest() {
        PluginInventory e = ender;
        if (e == null) {
            e = PluginInventory.ender(api.getUniqueId(), api);
            if (e == null) {
                throw new IllegalStateException("Player " + getName() + " is offline");
            }
            ender = e;
        }
        return e.api;
    }

    // --- что вокруг ---

    public boolean isTrackedBy(Player viewer) { return EntityFacet.tracks(viewer, api); }
    public java.util.Set<Player> getTrackedBy() {
        java.util.Set<Player> out = new java.util.HashSet<>();
        for (Player p : api.getWorld().getPlayers()) {
            if (isTrackedBy(p)) {
                out.add(p);
            }
        }
        return out;
    }
    public int getTicksLived() { return Math.max(1, api.getStatistic(org.bukkit.Statistic.TIME_SINCE_DEATH)); }
    public double getDefaultGravity() { return 0.08; }
    public double getGravity() { return 0.08; }
    public org.bukkit.SoundCategory getSoundCategory() { return org.bukkit.SoundCategory.PLAYERS; }
    public org.bukkit.entity.SpawnCategory getSpawnCategory() { return org.bukkit.entity.SpawnCategory.MISC; }
    public org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason getEntitySpawnReason() {
        return org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT;
    }
    public boolean fromMobSpawner() { return false; }
    public boolean hasAI() { return false; }
    public boolean isLeashed() { return false; }
    public boolean getRemoveWhenFarAway() { return false; }
    public org.bukkit.Sound getHurtSound() { return org.bukkit.Sound.ENTITY_PLAYER_HURT; }
    public org.bukkit.Sound getHurtSound(org.bukkit.damage.DamageSource s) { return org.bukkit.Sound.ENTITY_PLAYER_HURT; }
    public org.bukkit.Sound getDeathSound() { return org.bukkit.Sound.ENTITY_PLAYER_DEATH; }
    public org.bukkit.Sound getSwimSound() { return org.bukkit.Sound.ENTITY_PLAYER_SWIM; }
    public org.bukkit.Sound getSwimSplashSound() { return org.bukkit.Sound.ENTITY_PLAYER_SPLASH; }
    public org.bukkit.Sound getSwimHighSpeedSplashSound() { return org.bukkit.Sound.ENTITY_PLAYER_SPLASH_HIGH_SPEED; }

    public Player getKiller() {
        String reply = ent("killer");
        if (reply.isEmpty()) {
            return null;
        }
        PlayerImpl killer = server.onlineImpl(UUID.fromString(reply));
        return killer == null ? null : killer.api;
    }

    public void swingMainHand() { ent("swing 0"); }
    public void swingOffHand() { ent("swing 1"); }
    public void swingHand(org.bukkit.inventory.EquipmentSlot slot) {
        if (slot == org.bukkit.inventory.EquipmentSlot.OFF_HAND) {
            swingOffHand();
        } else {
            swingMainHand();
        }
    }
    public void playHurtAnimation(float yaw) { ent("hurtanim " + yaw); }
    public void broadcastHurtAnimation(Collection<Player> players) {
        for (Player p : players) {
            p.sendHurtAnimation(0);
        }
    }

    public int getPing() { return Integer.parseInt(ent("ping")); }
    public String getLocale() {
        String locale = ent("locale");
        return locale.isEmpty() ? "en_us" : locale.toLowerCase(java.util.Locale.ROOT);
    }
    public java.util.Locale locale() {
        java.util.Locale locale = net.kyori.adventure.translation.Translator.parseLocale(getLocale());
        return locale == null ? java.util.Locale.US : locale;
    }
    public String getClientBrandName() {
        String brand = ent("brand");
        return brand.isEmpty() ? null : brand;
    }

    public org.bukkit.util.Vector getEyeVector() { return getEyeLocation().toVector(); }

    // --- взгляд: лучи считает `RayTracing` ---

    public List<org.bukkit.block.Block> getLineOfSight(Set<Material> transparent, int maxDistance) {
        return RayTracing.lineOfSight(getEyeLocation(), transparent, maxDistance);
    }

    public org.bukkit.block.Block getTargetBlock(Set<Material> transparent, int maxDistance) {
        return RayTracing.targetBlock(getEyeLocation(), transparent, maxDistance);
    }

    public List<org.bukkit.block.Block> getLastTwoTargetBlocks(Set<Material> transparent, int maxDistance) {
        return RayTracing.lastTwo(getEyeLocation(), transparent, maxDistance);
    }

    public org.bukkit.util.RayTraceResult rayTraceBlocks(double maxDistance,
            org.bukkit.FluidCollisionMode fluid) {
        return RayTracing.sightBlocks(getEyeLocation(), maxDistance, fluid);
    }

    public org.bukkit.util.RayTraceResult rayTraceBlocks(double maxDistance) {
        return rayTraceBlocks(maxDistance, org.bukkit.FluidCollisionMode.NEVER);
    }

    public org.bukkit.block.Block getTargetBlockExact(int maxDistance, org.bukkit.FluidCollisionMode fluid) {
        var hit = rayTraceBlocks(maxDistance, fluid);
        return hit == null ? null : hit.getHitBlock();
    }

    public org.bukkit.block.Block getTargetBlockExact(int maxDistance) {
        return getTargetBlockExact(maxDistance, org.bukkit.FluidCollisionMode.NEVER);
    }

    public org.bukkit.block.BlockFace getTargetBlockFace(int maxDistance, org.bukkit.FluidCollisionMode fluid) {
        var hit = rayTraceBlocks(maxDistance, fluid);
        return hit == null ? null : hit.getHitBlockFace();
    }

    public org.bukkit.util.RayTraceResult rayTraceEntities(int maxDistance, boolean ignoreBlocks) {
        return RayTracing.sightEntities(api, getEyeLocation(), maxDistance, ignoreBlocks);
    }

    public org.bukkit.util.RayTraceResult rayTraceEntities(int maxDistance) {
        return rayTraceEntities(maxDistance, false);
    }

    public org.bukkit.entity.Entity getTargetEntity(int maxDistance, boolean ignoreBlocks) {
        var hit = rayTraceEntities(maxDistance, ignoreBlocks);
        return hit == null ? null : hit.getHitEntity();
    }

    public boolean hasLineOfSight(org.bukkit.entity.Entity other) {
        double eye = other instanceof org.bukkit.entity.LivingEntity living ? living.getEyeHeight()
                : other.getHeight() * 0.85;
        return RayTracing.clearPath(getEyeLocation(), other.getLocation().add(0, eye, 0));
    }

    public boolean hasLineOfSight(org.bukkit.Location location) {
        return RayTracing.clearPath(getEyeLocation(), location);
    }

    // --- Перезарядка предметов ---

    private int cooldown(String group) {
        String left = ent("cd " + group).trim();
        return left.isEmpty() ? 0 : Integer.parseInt(left);
    }

    private void setCooldown(String group, int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("Cannot have negative cooldown");
        }
        ent("setcd " + group + " " + ticks);
    }

    // `ServerItemCooldowns`: событие предмета или группы; отмена — не ставить.
    private void itemCooldown(org.bukkit.Material type, String group, int ticks) {
        if (ticks >= 0 && io.papermc.paper.event.player.PlayerItemCooldownEvent.getHandlerList()
                .getRegisteredListeners().length > 0) {
            var e = new io.papermc.paper.event.player.PlayerItemCooldownEvent(api, type,
                    org.bukkit.NamespacedKey.fromString(group), ticks);
            if (!e.callEvent()) {
                return;
            }
            ticks = e.getCooldown();
        }
        setCooldown(group, ticks);
    }

    private void groupCooldown(String group, int ticks) {
        if (ticks >= 0 && io.papermc.paper.event.player.PlayerItemGroupCooldownEvent.getHandlerList()
                .getRegisteredListeners().length > 0) {
            var e = new io.papermc.paper.event.player.PlayerItemGroupCooldownEvent(api,
                    org.bukkit.NamespacedKey.fromString(group), ticks);
            if (!e.callEvent()) {
                return;
            }
            ticks = e.getCooldown();
        }
        setCooldown(group, ticks);
    }

    private static String group(org.bukkit.Material material) {
        if (material == null || !material.isItem()) {
            throw new IllegalArgumentException("Material " + material + " is not an item");
        }
        return material.getKey().toString();
    }

    public int getCooldown(org.bukkit.Material material) { return cooldown(group(material)); }
    public boolean hasCooldown(org.bukkit.Material material) { return getCooldown(material) > 0; }
    public void setCooldown(org.bukkit.Material material, int ticks) { itemCooldown(material, group(material), ticks); }
    public int getCooldown(org.bukkit.inventory.ItemStack item) { return getCooldown(item.getType()); }
    public boolean hasCooldown(org.bukkit.inventory.ItemStack item) { return getCooldown(item) > 0; }
    public void setCooldown(org.bukkit.inventory.ItemStack item, int ticks) { setCooldown(item.getType(), ticks); }
    public int getCooldown(net.kyori.adventure.key.Key key) { return cooldown(key.asString()); }
    public void setCooldown(net.kyori.adventure.key.Key key, int ticks) { groupCooldown(key.asString(), ticks); }

    // --- Картинка только у этого игрока ---

    private void gameEvent(int event, float param) {
        ent("gameevent " + event + " " + param);
    }

    public void showDemoScreen() { gameEvent(5, 0f); }
    public void showWinScreen() { gameEvent(4, 1f); }
    public void showElderGuardian(boolean silent) { gameEvent(10, silent ? 0f : 1f); }
    public void stopAllSounds() { ent("stopsounds"); }
    public void sendHurtAnimation(float yaw) { ent("hurtself " + yaw); }

    public void sendExperienceChange(float progress) { sendExperienceChange(progress, getLevel()); }

    public void sendExperienceChange(float progress, int level) {
        if (!(progress >= 0f && progress <= 1f)) {
            throw new IllegalArgumentException("Experience progress must be between 0.0 and 1.0");
        }
        if (level < 0) {
            throw new IllegalArgumentException("Experience level must not be negative");
        }
        ent("xp " + progress + " " + level + " " + getTotalExperience());
    }

    public void sendHealthUpdate(double health, int food, float saturation) {
        ent("healthfx " + (float) health + " " + food + " " + saturation);
    }

    public void sendHealthUpdate() { sendHealthUpdate(getHealth(), getFoodLevel(), getSaturation()); }

    private volatile org.bukkit.Location compass;

    public void setCompassTarget(org.bukkit.Location target) {
        if (target == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        this.compass = target.clone();
        ent("compass " + target.getBlockX() + " " + target.getBlockY() + " " + target.getBlockZ());
    }

    public org.bukkit.Location getCompassTarget() {
        org.bukkit.Location target = this.compass;
        return target != null ? target.clone() : getWorld().getSpawnLocation();
    }

    // --- Статистика (ключи `Statistic` — ванильные) ---

    static String stat(org.bukkit.Statistic statistic, org.bukkit.Statistic.Type type, String value) {
        if (statistic == null) {
            throw new IllegalArgumentException("Statistic cannot be null");
        }
        boolean fits = type == org.bukkit.Statistic.Type.UNTYPED
                ? statistic.getType() == type
                : statistic.getType() == type || type == org.bukkit.Statistic.Type.ITEM
                        && statistic.getType() == org.bukkit.Statistic.Type.BLOCK;
        if (!fits || value == null && type != org.bukkit.Statistic.Type.UNTYPED) {
            throw new IllegalArgumentException("This statistic does not take that parameter: " + statistic);
        }
        String key = "minecraft:" + statPath(statistic);
        return type == org.bukkit.Statistic.Type.UNTYPED ? "minecraft:custom " + key : key + " " + value;
    }

    /**
     * Путь ванильной статистики: у `Statistic.getKey()` это имя константы, а
     * не ключ реестра. Расхождения — из `CraftStatistic`.
     */
    static String statPath(org.bukkit.Statistic statistic) {
        return switch (statistic.name()) {
            case "ARMOR_CLEANED" -> "clean_armor";
            case "BANNER_CLEANED" -> "clean_banner";
            case "DROP_COUNT" -> "drop";
            case "CAKE_SLICES_EATEN" -> "eat_cake_slice";
            case "ITEM_ENCHANTED" -> "enchant_item";
            case "CAULDRON_FILLED" -> "fill_cauldron";
            case "DISPENSER_INSPECTED" -> "inspect_dispenser";
            case "DROPPER_INSPECTED" -> "inspect_dropper";
            case "HOPPER_INSPECTED" -> "inspect_hopper";
            case "BEACON_INTERACTION" -> "interact_with_beacon";
            case "BREWINGSTAND_INTERACTION" -> "interact_with_brewingstand";
            case "CRAFTING_TABLE_INTERACTION" -> "interact_with_crafting_table";
            case "FURNACE_INTERACTION" -> "interact_with_furnace";
            case "CHEST_OPENED" -> "open_chest";
            case "ENDERCHEST_OPENED" -> "open_enderchest";
            case "SHULKER_BOX_OPENED" -> "open_shulker_box";
            case "NOTEBLOCK_PLAYED" -> "play_noteblock";
            case "RECORD_PLAYED" -> "play_record";
            case "PLAY_ONE_MINUTE" -> "play_time";
            case "FLOWER_POTTED" -> "pot_flower";
            case "TRAPPED_CHEST_TRIGGERED" -> "trigger_trapped_chest";
            case "NOTEBLOCK_TUNED" -> "tune_noteblock";
            case "CAULDRON_USED" -> "use_cauldron";
            case "BREAK_ITEM" -> "broken";
            case "CRAFT_ITEM" -> "crafted";
            case "DROP" -> "dropped";
            case "KILL_ENTITY" -> "killed";
            case "ENTITY_KILLED_BY" -> "killed_by";
            case "MINE_BLOCK" -> "mined";
            case "PICKUP" -> "picked_up";
            case "USE_ITEM" -> "used";
            default -> statistic.getKey().getKey();
        };
    }

    static String stat(org.bukkit.Statistic statistic) {
        return stat(statistic, org.bukkit.Statistic.Type.UNTYPED, null);
    }

    static String stat(org.bukkit.Statistic statistic, org.bukkit.Material material) {
        if (material == null) {
            throw new IllegalArgumentException("Material cannot be null");
        }
        var type = statistic.getType() == org.bukkit.Statistic.Type.BLOCK
                ? org.bukkit.Statistic.Type.BLOCK : org.bukkit.Statistic.Type.ITEM;
        return stat(statistic, type, material.getKey().toString());
    }

    static String stat(org.bukkit.Statistic statistic, org.bukkit.entity.EntityType entity) {
        if (entity == null || entity == org.bukkit.entity.EntityType.UNKNOWN) {
            throw new IllegalArgumentException("Entity type cannot be " + entity);
        }
        return stat(statistic, org.bukkit.Statistic.Type.ENTITY, entity.getKey().toString());
    }

    private int readStat(String key) {
        String v = ent("stat " + key).trim();
        return v.isEmpty() ? 0 : Integer.parseInt(v);
    }

    private void writeStat(String key, int value) {
        if (value < 0) {
            throw new IllegalArgumentException("Total statistic must be greater than zero");
        }
        ent("setstat " + key + " " + value);
    }

    private void addStat(String key, int amount) {
        if (amount < 1) {
            throw new IllegalArgumentException("Amount must be greater than 0");
        }
        writeStat(key, readStat(key) + amount);
    }

    private void subStat(String key, int amount) {
        if (amount < 1) {
            throw new IllegalArgumentException("Amount must be greater than 0");
        }
        writeStat(key, Math.max(0, readStat(key) - amount));
    }

    public int getStatistic(org.bukkit.Statistic s) { return readStat(stat(s)); }
    public int getStatistic(org.bukkit.Statistic s, org.bukkit.Material m) { return readStat(stat(s, m)); }
    public int getStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) { return readStat(stat(s, e)); }
    public void setStatistic(org.bukkit.Statistic s, int v) { writeStat(stat(s), v); }
    public void setStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int v) { writeStat(stat(s, m), v); }
    public void setStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int v) { writeStat(stat(s, e), v); }
    public void incrementStatistic(org.bukkit.Statistic s) { addStat(stat(s), 1); }
    public void incrementStatistic(org.bukkit.Statistic s, int n) { addStat(stat(s), n); }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m) { addStat(stat(s, m), 1); }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int n) { addStat(stat(s, m), n); }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) { addStat(stat(s, e), 1); }
    public void incrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int n) { addStat(stat(s, e), n); }
    public void decrementStatistic(org.bukkit.Statistic s) { subStat(stat(s), 1); }
    public void decrementStatistic(org.bukkit.Statistic s, int n) { subStat(stat(s), n); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m) { subStat(stat(s, m), 1); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.Material m, int n) { subStat(stat(s, m), n); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e) { subStat(stat(s, e), 1); }
    public void decrementStatistic(org.bukkit.Statistic s, org.bukkit.entity.EntityType e, int n) { subStat(stat(s, e), n); }

    // --- Как `OfflinePlayer` ---

    private OfflinePlayerImpl offline() {
        return new OfflinePlayerImpl(server, id, getName());
    }

    public boolean hasPlayedBefore() { return offline().hasPlayedBefore(); }
    public boolean isBanned() { return offline().isBanned(); }
    public boolean isWhitelisted() { return offline().isWhitelisted(); }
    public void setWhitelisted(boolean value) { offline().setWhitelisted(value); }
    public long getFirstPlayed() { return offline().getFirstPlayed(); }
    public long getLastPlayed() { return offline().getLastPlayed(); }
    public long getLastLogin() { return loggedIn; }
    private final long loggedIn = System.currentTimeMillis();
    public long getLastSeen() { return System.currentTimeMillis(); }

    /** Присед из `player_input`: меняется сразу, без ожидания тика. */
    public boolean isSneaking() { return state().sneaking(); }

    /** Планировщик задач этого игрока: на Folia — поток региона, у нас общий. */
    private io.papermc.paper.threadedregions.scheduler.EntityScheduler scheduler;

    public io.papermc.paper.threadedregions.scheduler.EntityScheduler getScheduler() {
        if (scheduler == null) {
            scheduler = server.folia().entity(() -> !online);
        }
        return scheduler;
    }

    public org.bukkit.Location getLocation() {
        State s = state();
        return new org.bukkit.Location(server.world(s.dim()).api, s.x(), s.y(), s.z(), s.yaw(), s.pitch());
    }

    public org.bukkit.Location getEyeLocation() { return getLocation().add(0, getEyeHeight(), 0); }

    public org.bukkit.util.Vector getVelocity() { return velocity.clone(); }

    public void setVelocity(org.bukkit.util.Vector v) {
        if (v == null) {
            throw new IllegalArgumentException("Velocity cannot be null");
        }
        velocity = v.clone();
        control("velocity " + v.getX() + " " + v.getY() + " " + v.getZ());
    }

    private static String hideKey(Plugin plugin) {
        return plugin == null ? "*" : plugin.getName();
    }

    /** {@code CraftPlayer.addInvertedVisibility}: стала ли видимость обратной. */
    private boolean invert(Plugin plugin, org.bukkit.entity.Entity entity) {
        boolean[] first = new boolean[1];
        hidden.compute(entity.getUniqueId(), (k, keys) -> {
            first[0] = keys == null;
            Set<String> now = keys == null ? java.util.concurrent.ConcurrentHashMap.newKeySet() : keys;
            now.add(hideKey(plugin));
            return now;
        });
        return first[0];
    }

    /** {@code removeInvertedVisibility}: чужое решение плагин не снимает. */
    private boolean restore(Plugin plugin, org.bukkit.entity.Entity entity) {
        boolean[] last = new boolean[1];
        hidden.computeIfPresent(entity.getUniqueId(), (k, keys) -> {
            keys.remove(hideKey(plugin));
            last[0] = keys.isEmpty();
            return last[0] ? null : keys;
        });
        return last[0];
    }

    private void flipped(org.bukkit.entity.Entity entity, boolean on, boolean visible) {
        playerEffect("flip " + entity.getEntityId() + (on ? " 1" : " 0"));
        org.bukkit.Bukkit.getPluginManager().callEvent(visible
                ? new org.bukkit.event.player.PlayerShowEntityEvent((Player) api, entity)
                : new org.bukkit.event.player.PlayerHideEntityEvent((Player) api, entity));
    }

    private void visible(Plugin plugin, org.bukkit.entity.Entity entity, boolean visible) {
        if (!online || api.equals(entity)) {
            return;
        }
        boolean on = entity.isVisibleByDefault() != visible;
        if (on ? invert(plugin, entity) : restore(plugin, entity)) {
            flipped(entity, on, visible);
        }
    }

    public void hideEntity(Plugin plugin, org.bukkit.entity.Entity entity) {
        if (entity == null) {
            throw new IllegalArgumentException("Entity hidden cannot be null");
        }
        visible(plugin, entity, false);
    }

    public void showEntity(Plugin plugin, org.bukkit.entity.Entity entity) {
        if (entity == null) {
            throw new IllegalArgumentException("Entity show cannot be null");
        }
        visible(plugin, entity, true);
    }

    /** {@code setVisibleByDefault}: личные решения игроков сбрасываются. */
    static void visibleByDefault(ChunkwakeServer server, org.bukkit.entity.Entity entity, boolean visible) {
        int id = entity.getEntityId();
        if (visible ? !server.hiddenByDefault.remove(id) : !server.hiddenByDefault.add(id)) {
            return;
        }
        Bridge.world("visdefault " + id + (visible ? " 1" : " 0"));
        for (PlayerImpl p : server.online.values()) {
            if (!p.api.equals(entity) && p.hidden.remove(entity.getUniqueId()) == null) {
                org.bukkit.Bukkit.getPluginManager().callEvent(visible
                        ? new org.bukkit.event.player.PlayerShowEntityEvent((Player) p.api, entity)
                        : new org.bukkit.event.player.PlayerHideEntityEvent((Player) p.api, entity));
            }
        }
    }

    public boolean isVisibleByDefault() { return !server.hiddenByDefault.contains(api.getEntityId()); }
    public void setVisibleByDefault(boolean visible) { visibleByDefault(server, api, visible); }

    /** {@code onEntityRemove}: вышедший игрок забыт, новый вход — новая сущность. */
    void forget(PlayerImpl other) { hidden.remove(other.id); }

    public void hidePlayer(Player player) { hideEntity(null, player); }
    public void hidePlayer(Plugin plugin, Player player) { hideEntity(plugin, player); }
    public void showPlayer(Plugin plugin, Player player) { showEntity(plugin, player); }
    public void showPlayer(Player player) { showEntity(null, player); }

    public boolean canSee(org.bukkit.entity.Entity entity) {
        if (entity == null || (entity instanceof Player p && !p.isOnline())) {
            return false;
        }
        return api.equals(entity) || entity.isVisibleByDefault() != hidden.containsKey(entity.getUniqueId());
    }

    public boolean canSee(Player player) { return canSee((org.bukkit.entity.Entity) player); }

    public java.util.List<org.bukkit.entity.Entity> getNearbyEntities(double x, double y, double z) {
        java.util.List<org.bukkit.entity.Entity> out = new java.util.ArrayList<>();
        for (org.bukkit.entity.Entity e : getWorld().getNearbyEntities(getLocation(), x, y, z)) {
            if (e != api && !e.equals(api)) {
                out.add(e);
            }
        }
        return out;
    }

    public java.util.concurrent.CompletableFuture<Boolean> teleportAsync(
            org.bukkit.Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) {
        return java.util.concurrent.CompletableFuture.completedFuture(teleport(to, cause));
    }

    public boolean performCommand(String command) {
        return command != null && server.dispatchCommand(api, command);
    }

    public boolean teleport(org.bukkit.Location to) {
        return teleport(to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause.PLUGIN);
    }

    public boolean teleport(org.bukkit.entity.Entity target) { return teleport(target.getLocation()); }

    /** Как {@code CraftPlayer.teleport}: событие, отмена — остаёмся на месте. */
    public boolean teleport(org.bukkit.Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) {
        if (!online || isDead()) {
            return false;
        }
        var e = new org.bukkit.event.player.PlayerTeleportEvent(api, getLocation(), to.clone(), cause);
        server.api.getPluginManager().callEvent(e);
        if (e.isCancelled() || e.getTo() == null) {
            return false;
        }
        org.bukkit.Location t = e.getTo();
        // Мир цели последним словом: другой мир — переход измерения в Rust.
        WorldImpl target = t.getWorld() != null ? WorldImpl.of(t.getWorld()) : null;
        String dim = target != null ? target.dim : state().dim();
        control("tp " + t.getX() + " " + t.getY() + " " + t.getZ() + " " + t.getYaw() + " " + t.getPitch() + " " + dim);
        return true;
    }

    @SuppressWarnings("deprecation")
    public GameMode getGameMode() { return GameMode.getByValue(state().gameMode()); }

    /** Как {@code CraftPlayer.setGameMode}: событие с причиной PLUGIN, отмена — без смены. */
    @SuppressWarnings("deprecation")
    public void setGameMode(GameMode mode) {
        if (mode == null) {
            throw new IllegalArgumentException("GameMode cannot be null");
        }
        if (mode == getGameMode()) {
            return;
        }
        PlayerGameModeChangeEvent e = new PlayerGameModeChangeEvent(api, mode,
                PlayerGameModeChangeEvent.Cause.PLUGIN, null);
        server.api.getPluginManager().callEvent(e);
        if (!e.isCancelled()) {
            control("mode " + mode.getValue());
        }
    }

    @Override
    public String toString() {
        return "ChunkwakePlayer{name=" + name + "}";
    }
}
