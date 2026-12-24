package dev.chunkwake.bridge;

import io.papermc.paper.entity.LookAnchor;
import io.papermc.paper.entity.PlayerGiveResult;
import java.io.ByteArrayOutputStream;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Date;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.md_5.bungee.api.chat.BaseComponent;
import net.md_5.bungee.api.chat.TextComponent;
import org.bukkit.BanEntry;
import org.bukkit.BanList;
import org.bukkit.DyeColor;
import org.bukkit.EntityEffect;
import org.bukkit.GameMode;
import org.bukkit.Input;
import org.bukkit.Instrument;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Note;
import org.bukkit.SoundCategory;
import org.bukkit.WeatherType;
import org.bukkit.attribute.Attribute;
import org.bukkit.block.Block;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/**
 * Личные настройки игрока: скорости, время и погода, таб-лист, перезарядка
 * удара, блокировки и пакеты, которые видит только он. Значения держит Rust
 * ({@code player_prefs.rs}); здесь — проверки аргументов и формы Bukkit.
 */
public abstract class PlayerSettings {
    abstract Player player();
    abstract UUID uuid();
    abstract ChunkwakeServer host();
    abstract void control(String line);
    abstract PlayerImpl.State state();

    final String ask(String line) {
        return player().isOnline() ? Bridge.world("player " + uuid() + " " + line) : "0";
    }

    /** Ответ {@code prefs}: ходьба, полёт, время, сдвиг, относительное, дождь, режим, клавиши, заряд. */
    private String[] prefs() {
        String[] p = ask("prefs").split(" ");
        return p.length >= 9 ? p : new String[] {"0.1", "0.05", "0", "0", "1", "-1", "-1", "0", "0"};
    }

    private static String hex(String text) {
        return HexFormat.of().formatHex(text.getBytes(StandardCharsets.UTF_8));
    }

    private static String json(Component text) {
        return hex(GsonComponentSerializer.gson().serialize(text));
    }

    // --- имя и таб-лист ---

    private volatile Component display;
    private volatile Component listName;
    private volatile int listOrder;
    private final Set<UUID> unlisted = ConcurrentHashMap.newKeySet();

    public Component displayName() { return display != null ? display : Component.text(player().getName()); }

    public void displayName(Component name) { display = name; }

    public String getDisplayName() { return legacy(displayName()); }

    public void setDisplayName(String name) { display = name == null ? null : ChunkwakeServer.legacy(name); }

    private static String legacy(Component text) {
        return LegacyComponentSerializer.legacySection().serialize(text);
    }

    public Component playerListName() {
        return listName != null ? listName : Component.text(player().getName());
    }

    public void playerListName(Component name) {
        listName = name;
        ask("tabname " + (name == null ? "-" : json(name)));
    }

    public String getPlayerListName() { return legacy(playerListName()); }

    public void setPlayerListName(String name) {
        playerListName(name == null || name.equals(player().getName()) ? null : ChunkwakeServer.legacy(name));
    }

    public int getPlayerListOrder() { return listOrder; }

    public void setPlayerListOrder(int order) {
        if (order < 0) {
            throw new IllegalArgumentException("order cannot be negative");
        }
        listOrder = order;
        ask("taborder " + order);
    }

    public boolean isListed(Player other) { return !unlisted.contains(other.getUniqueId()); }

    public boolean unlistPlayer(Player other) {
        if (!player().canSee(other) || !unlisted.add(other.getUniqueId())) {
            return false;
        }
        ask("listed " + other.getUniqueId() + " 0");
        return true;
    }

    public boolean listPlayer(Player other) {
        if (!player().canSee(other)) {
            throw new IllegalStateException("Player cannot see other player");
        }
        if (!unlisted.remove(other.getUniqueId())) {
            return false;
        }
        ask("listed " + other.getUniqueId() + " 1");
        return true;
    }

    // --- скорости ---

    private static void validateSpeed(float value) {
        if (!(value <= 1f && value >= -1f)) {
            throw new IllegalArgumentException("Speed value (" + value + ") need to be between -1f and 1f");
        }
    }

    public float getWalkSpeed() { return Float.parseFloat(prefs()[0]) * 2f; }

    public void setWalkSpeed(float value) {
        validateSpeed(value);
        ask("walkspeed " + value / 2f);
        var speed = player().getAttribute(Attribute.MOVEMENT_SPEED);
        if (speed != null) {
            speed.setBaseValue(value / 2f);
        }
    }

    public float getFlySpeed() { return Float.parseFloat(prefs()[1]) * 2f; }

    public void setFlySpeed(float value) {
        validateSpeed(value);
        ask("flyspeed " + value / 2f);
    }

    // --- полёт, присед, спринт ---

    public boolean getAllowFlight() { return (state().num(29, 0) & 2) != 0; }

    public void setAllowFlight(boolean value) { control("allowflight " + (value ? 1 : 0)); }

    public boolean isFlying() { return (state().num(29, 0) & 4) != 0; }

    public void setFlying(boolean value) {
        if (value && !getAllowFlight()) {
            throw new IllegalArgumentException("Player is not allowed to fly (check #getAllowFlight())");
        }
        control("flying " + (value ? 1 : 0));
    }

    public void setSneaking(boolean value) { control("sneak " + (value ? 1 : 0)); }

    public void setSprinting(boolean value) { control("sprint " + (value ? 1 : 0)); }

    public Input getCurrentInput() {
        return Stub.of(Input.class, new PlayerEventTable.Keys(Integer.parseInt(prefs()[7])));
    }

    // --- время и погода ---

    public void setPlayerTime(long time, boolean relative) {
        ask("time " + time + " " + (relative ? 1 : 0));
    }

    public long getPlayerTime() { return Long.parseLong(prefs()[2]); }

    public long getPlayerTimeOffset() { return Long.parseLong(prefs()[3]); }

    public boolean isPlayerTimeRelative() { return prefs()[4].equals("1"); }

    public void resetPlayerTime() { ask("time reset"); }

    public void setPlayerWeather(WeatherType type) {
        if (type == null) {
            throw new IllegalArgumentException("type cannot be null");
        }
        ask("weather " + (type == WeatherType.DOWNFALL ? "rain" : "clear"));
    }

    public WeatherType getPlayerWeather() {
        return switch (prefs()[5]) {
            case "1" -> WeatherType.DOWNFALL;
            case "0" -> WeatherType.CLEAR;
            default -> null;
        };
    }

    public void resetPlayerWeather() { ask("weather reset"); }

    // --- бой ---

    public GameMode getPreviousGameMode() {
        int mode = Integer.parseInt(prefs()[6]);
        return mode < 0 ? null : GameMode.getByValue(mode);
    }

    public float getCooldownPeriod() {
        var speed = player().getAttribute(Attribute.ATTACK_SPEED);
        return (float) (1.0 / (speed == null ? 4.0 : speed.getValue()) * 20.0);
    }

    public float getCooledAttackStrength(float adjustTicks) {
        float ticks = Long.parseLong(prefs()[8]) + adjustTicks;
        return Math.clamp(ticks / getCooldownPeriod(), 0f, 1f);
    }

    public float getAttackCooldown() { return getCooledAttackStrength(0.5f); }

    public void resetCooldown() { control("resetattack"); }

    // --- масштаб здоровья ---

    private volatile double healthScale = 20;
    private volatile boolean healthScaled;

    public boolean isHealthScaled() { return healthScaled; }

    public double getHealthScale() { return healthScale; }

    public void setHealthScale(double value) {
        if (!(value > 0 && value <= Float.MAX_VALUE)) {
            throw new IllegalArgumentException("Health value (" + value + ") must be greater than 0");
        }
        healthScale = value;
        setHealthScaled(true);
    }

    public void setHealthScaled(boolean scaled) {
        healthScaled = scaled;
        control("healthscale" + (scaled ? " " + (float) healthScale : ""));
    }

    // --- чат и команды ---

    public void chat(String message) {
        if (message == null) {
            throw new IllegalArgumentException("message cannot be null");
        }
        if (message.startsWith("/")) {
            player().performCommand(message.substring(1));
        } else {
            control("chat " + message.replace('\n', ' '));
        }
    }

    public void sendRawMessage(String message) {
        if (message != null) {
            player().sendMessage(ChunkwakeServer.legacy(message));
        }
    }

    public void updateCommands() { ask("commands"); }

    public void sendOpLevel(byte level) {
        if (level < 0 || level > 4) {
            throw new IllegalArgumentException("Level must be between 0 and 4 but was " + level);
        }
        ask("oplevel " + level);
    }

    public void addCustomChatCompletions(Collection<String> completions) { completions(0, completions); }

    public void removeCustomChatCompletions(Collection<String> completions) { completions(1, completions); }

    public void setCustomChatCompletions(Collection<String> completions) { completions(2, completions); }

    public void addAdditionalChatCompletions(Collection<String> completions) { addCustomChatCompletions(completions); }

    public void removeAdditionalChatCompletions(Collection<String> completions) {
        removeCustomChatCompletions(completions);
    }

    private void completions(int action, Collection<String> completions) {
        Body body = new Body().varInt(action).varInt(completions.size());
        completions.forEach(body::string);
        body.send("custom_chat_completions");
    }

    // --- блоки и сущности только для этого игрока ---

    public boolean breakBlock(Block block) {
        if (block == null || block.getWorld() != player().getWorld()) {
            throw new IllegalArgumentException("Cannot break blocks across worlds");
        }
        if (block.isEmpty()) {
            return false;
        }
        control("break " + block.getX() + " " + block.getY() + " " + block.getZ());
        return true;
    }

    public void sendBlockDamage(Location at, float progress) { sendBlockDamage(at, progress, player().getEntityId()); }

    public void sendBlockDamage(Location at, float progress, Entity source) {
        sendBlockDamage(at, progress, source.getEntityId());
    }

    public void sendBlockDamage(Location at, float progress, int source) {
        if (at == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (!(progress >= 0f && progress <= 1f)) {
            throw new IllegalArgumentException("progress must be between 0.0 and 1.0 (inclusive)");
        }
        int stage = progress == 0f ? -1 : (int) (9 * progress);
        new Body().varInt(source).block(at.getBlockX(), at.getBlockY(), at.getBlockZ()).u8(stage)
                .send("block_destruction");
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public void sendMultiBlockChange(Map changes) {
        StringBuilder line = new StringBuilder("blocks");
        int count = 0;
        for (Map.Entry<Object, BlockData> e : ((Map<Object, BlockData>) changes).entrySet()) {
            int x, y, z;
            if (e.getKey() instanceof io.papermc.paper.math.Position p) {
                x = p.blockX();
                y = p.blockY();
                z = p.blockZ();
            } else {
                Location l = (Location) e.getKey();
                x = l.getBlockX();
                y = l.getBlockY();
                z = l.getBlockZ();
            }
            BlockChangeWire.append(line, x, y, z, e.getValue().getAsString());
            if (++count == BlockChangeWire.BATCH) {
                ask(line.toString());
                line = new StringBuilder("blocks");
                count = 0;
            }
        }
        if (count != 0) {
            ask(line.toString());
        }
    }

    public void sendSignChange(Location at, List<? extends Component> lines, DyeColor color, boolean glow) {
        if (at == null || color == null) {
            throw new IllegalArgumentException("Location and DyeColor cannot be null");
        }
        if (lines != null && lines.size() < 4) {
            throw new IllegalArgumentException("Must have at least 4 lines");
        }
        StringBuilder line = new StringBuilder("sign ").append(at.getBlockX()).append(' ')
                .append(at.getBlockY()).append(' ').append(at.getBlockZ()).append(' ')
                .append(color.name().toLowerCase(java.util.Locale.ROOT)).append(glow ? " 1" : " 0");
        for (int i = 0; i < 4; i++) {
            Component text = lines == null ? null : lines.get(i);
            line.append(' ').append(json(text == null ? Component.empty() : text));
        }
        ask(line.toString());
    }

    public void sendSignChange(Location at, String[] lines, DyeColor color, boolean glow) {
        if (lines != null && lines.length < 4) {
            throw new IllegalArgumentException("Must have at least 4 lines (" + lines.length + ")");
        }
        List<Component> text = null;
        if (lines != null) {
            text = new ArrayList<>();
            for (String line : lines) {
                text.add(line == null ? Component.empty() : ChunkwakeServer.legacy(line));
            }
        }
        sendSignChange(at, text, color, glow);
    }

    public void sendEquipmentChange(LivingEntity entity, EquipmentSlot slot, ItemStack item) {
        java.util.HashMap<EquipmentSlot, ItemStack> one = new java.util.HashMap<>();
        one.put(slot, item);
        sendEquipmentChange(entity, one);
    }

    public void sendEquipmentChange(LivingEntity entity, Map<EquipmentSlot, ItemStack> items) {
        if (entity == null || items == null || items.isEmpty()) {
            throw new IllegalArgumentException("Entity and items cannot be null or empty");
        }
        StringBuilder out = new StringBuilder("equip ").append(entity.getEntityId());
        for (var e : items.entrySet()) {
            String stack = e.getValue() == null ? null : StackImpl.line(e.getValue());
            out.append('\n').append(wireSlot(e.getKey())).append(' ').append(stack == null ? "-" : stack);
        }
        ask(out.toString());
    }

    /** {@code getId} у {@code net.minecraft.world.entity.EquipmentSlot}, а не порядок Bukkit. */
    private static int wireSlot(EquipmentSlot slot) {
        return switch (slot) {
            case HAND -> 0;
            case FEET -> 1;
            case LEGS -> 2;
            case CHEST -> 3;
            case HEAD -> 4;
            case OFF_HAND -> 5;
            case BODY -> 6;
            case SADDLE -> 7;
        };
    }

    public void sendPotionEffectChange(LivingEntity entity, PotionEffect effect) {
        int flags = (effect.isAmbient() ? 1 : 0) | (effect.hasParticles() ? 2 : 0) | (effect.hasIcon() ? 4 : 0);
        ask("potion " + entity.getEntityId() + " " + effect.getType().getKey() + " " + effect.getAmplifier()
                + " " + effect.getDuration() + " " + flags);
    }

    public void sendPotionEffectChangeRemove(LivingEntity entity, PotionEffectType type) {
        ask("unpotion " + entity.getEntityId() + " " + type.getKey());
    }

    public void sendEntityEffect(EntityEffect effect, Entity target) {
        if (effect == null || target == null) {
            throw new IllegalArgumentException("Effect and target cannot be null");
        }
        if (effect.isApplicableTo(target)) {
            ask("entevent " + target.getEntityId() + " " + effect.getData());
        }
    }

    public void playNote(Location at, Instrument instrument, Note note) {
        if (instrument.getSound() != null) {
            player().playSound(at, instrument.getSound(), SoundCategory.RECORDS, 3f, note.getPitch());
        }
    }

    // --- взгляд и камера ---

    private volatile Entity camera;

    public Entity getSpectatorTarget() { return camera != null && camera.isValid() ? camera : null; }

    public void setSpectatorTarget(Entity target) {
        if (player().getGameMode() != GameMode.SPECTATOR) {
            throw new IllegalStateException("Player must be in spectator mode");
        }
        camera = target;
        ask("camera " + (target == null ? player() : target).getEntityId());
    }

    public void setRotation(float yaw, float pitch) {
        if (!Float.isFinite(yaw) || !Float.isFinite(pitch)) {
            throw new IllegalArgumentException("yaw and pitch must be finite");
        }
        new Body().f32(yaw).u8(0).f32(pitch).u8(0).send("player_rotation");
    }

    public void lookAt(double x, double y, double z, LookAnchor anchor) {
        look(x, y, z, anchor).u8(0).send("player_look_at");
    }

    public void lookAt(io.papermc.paper.math.Position at, LookAnchor anchor) {
        lookAt(at.x(), at.y(), at.z(), anchor);
    }

    public void lookAt(Entity entity, LookAnchor own, LookAnchor theirs) {
        Location at = entity.getLocation();
        double y = at.getY() + (theirs == LookAnchor.EYES ? entity.getHeight() * 0.85 : 0);
        look(at.getX(), y, at.getZ(), own).u8(1).varInt(entity.getEntityId())
                .varInt(theirs == LookAnchor.EYES ? 1 : 0).send("player_look_at");
    }

    private Body look(double x, double y, double z, LookAnchor anchor) {
        return new Body().varInt(anchor == LookAnchor.EYES ? 1 : 0).f64(x).f64(y).f64(z);
    }

    // --- видимость чанков ---

    public int getViewDistance() { return ownView > 0 ? ownView : player().getWorld().getViewDistance(); }

    private volatile int ownView = -1;

    public void setViewDistance(int distance) {
        if (distance != -1 && (distance < 2 || distance > 32)) {
            throw new IllegalArgumentException("View distance " + distance + " is out of range [2, 32]");
        }
        ownView = distance;
        control("viewdistance" + (distance < 0 ? "" : " " + distance));
    }

    public int getSendViewDistance() {
        return ownView > 0 ? ownView : Math.min(getViewDistance(), player().getClientViewDistance());
    }

    public int getSimulationDistance() { return player().getWorld().getSimulationDistance(); }

    public boolean isChunkSent(long key) {
        int radius = getSendViewDistance();
        Location at = player().getLocation();
        int dx = (int) key - (at.getBlockX() >> 4);
        int dz = (int) (key >> 32) - (at.getBlockZ() >> 4);
        return inView(dx, dz, radius);
    }

    /** {@code ChunkTrackingView.isInViewDistance}: круг, а не квадрат. */
    private static boolean inView(int dx, int dz, int radius) {
        int x = Math.max(0, Math.abs(dx) - 1);
        int z = Math.max(0, Math.abs(dz) - 1);
        int far = Math.max(0, Math.max(x, z) - 1);
        int near = Math.min(x, z);
        return (long) near * near + (long) far * far < (long) radius * radius;
    }

    public Set<Long> getSentChunkKeys() {
        int radius = getSendViewDistance();
        Location at = player().getLocation();
        int cx = at.getBlockX() >> 4;
        int cz = at.getBlockZ() >> 4;
        Set<Long> out = new java.util.HashSet<>();
        for (int x = -radius - 1; x <= radius + 1; x++) {
            for (int z = -radius - 1; z <= radius + 1; z++) {
                if (inView(x, z, radius)) {
                    out.add((cx + x) & 0xffffffffL | (long) (cz + z) << 32);
                }
            }
        }
        return out;
    }

    public Set<org.bukkit.Chunk> getSentChunks() {
        Set<org.bukkit.Chunk> out = new java.util.HashSet<>();
        for (long key : getSentChunkKeys()) {
            out.add(player().getWorld().getChunkAt((int) key, (int) (key >> 32), false));
        }
        return out;
    }

    // --- предметы и опыт ---

    private record Given(Collection<ItemStack> leftovers, Collection<Item> drops) implements PlayerGiveResult {
    }

    public PlayerGiveResult give(Collection<ItemStack> items, boolean dropIfFull) {
        List<ItemStack> left = new ArrayList<>();
        List<Item> drops = new ArrayList<>();
        for (ItemStack item : items) {
            if (item == null || item.isEmpty()) {
                throw new IllegalArgumentException("Cannot give an empty item");
            }
            for (ItemStack rest : player().getInventory().addItem(item.clone()).values()) {
                left.add(rest);
                if (dropIfFull) {
                    Item drop = player().getWorld().dropItem(player().getLocation(), rest);
                    drop.setOwner(uuid());
                    drops.add(drop);
                }
            }
        }
        return new Given(List.copyOf(left), List.copyOf(drops));
    }

    public void setExperienceLevelAndProgress(int total) {
        if (total < 0) {
            throw new IllegalArgumentException("Total experience points must not be negative (" + total + ")");
        }
        int level = 0;
        int left = total;
        for (int need = 7; left >= need; ) {
            left -= need;
            level++;
            need = level >= 30 ? 112 + (level - 30) * 9 : level >= 15 ? 37 + (level - 15) * 5 : 7 + level * 2;
        }
        player().setLevel(level);
        player().setExp((float) left / player().getExpToLevel());
    }

    // --- заголовки старого API ---

    public void hideTitle() { player().clearTitle(); }

    public void sendTitle(com.destroystokyo.paper.Title title) { ((PlayerImpl) this).showTitle(title); }

    public void updateTitle(com.destroystokyo.paper.Title title) { ((PlayerImpl) this).showTitle(title); }

    public void setTitleTimes(int fadeIn, int stay, int fadeOut) {
        ask("times " + fadeIn + " " + stay + " " + fadeOut);
    }

    public void setSubtitle(BaseComponent subtitle) { setSubtitle(new BaseComponent[] {subtitle}); }

    public void setSubtitle(BaseComponent[] subtitle) {
        ask("title subtitle " + GsonComponentSerializer.gson()
                .serialize(ChunkwakeServer.legacy(TextComponent.toLegacyText(subtitle))));
    }

    // --- соединение ---

    public SocketAddress getSocketAddress() { return player().getAddress(); }

    public InetSocketAddress getHAProxyAddress() { return null; }

    public boolean isTransferred() { return false; }

    public void storeCookie(NamespacedKey key, byte[] value) {
        if (value.length > 5120) {
            throw new IllegalArgumentException("Cookie value too large, must be smaller than 5120 bytes");
        }
        new Body().string(key.toString()).varInt(value.length).bytes(value).send("store_cookie");
    }

    public void transfer(String host, int port) { control("transfer " + port + " " + host); }

    // --- баны ---

    @SuppressWarnings({"unchecked", "rawtypes"})
    private BanEntry ban(BanList.Type type, String target, String reason, Date until, String source, boolean kick) {
        BanEntry entry = ((BanList) host().getBanList(type)).addBan(target, reason, until, source);
        if (kick) {
            player().kickPlayer(reason);
        }
        return entry;
    }

    private static Date date(Instant at) { return at == null ? null : Date.from(at); }

    private static Date date(Duration time) { return time == null ? null : date(Instant.now().plus(time)); }

    public BanEntry<?> ban(String reason, Date until, String source, boolean kick) {
        return ban(BanList.Type.NAME, player().getName(), reason, until, source, kick);
    }

    public BanEntry<?> ban(String reason, Instant until, String source, boolean kick) {
        return ban(reason, date(until), source, kick);
    }

    public BanEntry<?> ban(String reason, Duration time, String source, boolean kick) {
        return ban(reason, date(time), source, kick);
    }

    public BanEntry<?> banIp(String reason, Date until, String source, boolean kick) {
        String ip = player().getAddress().getAddress().getHostAddress();
        return ban(BanList.Type.IP, ip, reason, until, source, kick);
    }

    public BanEntry<?> banIp(String reason, Instant until, String source, boolean kick) {
        return banIp(reason, date(until), source, kick);
    }

    public BanEntry<?> banIp(String reason, Duration time, String source, boolean kick) {
        return banIp(reason, date(time), source, kick);
    }

    /** Тело пакета в формате сети; номер пакета добавляет Rust. */
    final class Body {
        private final ByteArrayOutputStream out = new ByteArrayOutputStream();

        Body u8(int v) {
            out.write(v);
            return this;
        }

        Body bytes(byte[] v) {
            out.writeBytes(v);
            return this;
        }

        Body varInt(int v) {
            while ((v & ~0x7f) != 0) {
                out.write(v & 0x7f | 0x80);
                v >>>= 7;
            }
            return u8(v);
        }

        Body f32(float v) { return bytes(ByteBuffer.allocate(4).putFloat(v).array()); }

        Body f64(double v) { return bytes(ByteBuffer.allocate(8).putDouble(v).array()); }

        Body string(String v) {
            byte[] utf = v.getBytes(StandardCharsets.UTF_8);
            return varInt(utf.length).bytes(utf);
        }

        /** {@code BlockPos.asLong}. */
        Body block(int x, int y, int z) {
            long packed = (x & 0x3ffffffL) << 38 | (z & 0x3ffffffL) << 12 | y & 0xfffL;
            return bytes(ByteBuffer.allocate(8).putLong(packed).array());
        }

        void send(String packet) {
            ask("packet " + packet + " " + HexFormat.of().formatHex(out.toByteArray()));
        }
    }
}
