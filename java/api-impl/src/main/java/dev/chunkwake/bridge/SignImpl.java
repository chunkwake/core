package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.HangingSign;
import org.bukkit.block.Sign;
import org.bukkit.block.sign.Side;
import org.bukkit.block.sign.SignSide;
import org.bukkit.entity.Player;

/**
 * {@link Sign} и {@link HangingSign}: снимок блок-сущности таблички, как
 * {@code CraftSign}. Правки живут в снимке до {@code update()}, который пишет
 * текст, цвет, свечение и воск в Rust (запрос {@code sign x y z}).
 */
final class SignImpl extends BlockSnapshots.Tile {
    private static final GsonComponentSerializer GSON = GsonComponentSerializer.gson();
    private static final LegacyComponentSerializer LEGACY = LegacyComponentSerializer.legacySection();

    private final boolean hanging;
    private boolean waxed;
    private UUID editor;
    private final SideImpl front;
    private final SideImpl back;

    private SignImpl(Block block, JsonObject o) {
        super(o.get("hanging").getAsBoolean() ? HangingSign.class : Sign.class);
        this.hanging = o.get("hanging").getAsBoolean();
        this.waxed = o.get("waxed").getAsBoolean();
        JsonElement e = o.get("editor");
        this.editor = e == null || e.isJsonNull() ? null : UUID.fromString(e.getAsString());
        this.front = new SideImpl(o.getAsJsonObject("front"));
        this.back = new SideImpl(o.getAsJsonObject("back"));
    }

    /** Табличка в этом блоке; не табличка — {@code null}. */
    static Sign of(Block block) {
        String json = WorldImpl.request(block.getWorld(), "sign " + block.getX() + " " + block.getY() + " " + block.getZ());
        return of(block, json);
    }

    /** Снимок из ответа Rust ({@code sign x y z}); пусто — {@code null}. */
    static Sign of(Block block, String json) {
        if (json == null || json.isEmpty()) {
            return null;
        }
        SignImpl sign = new SignImpl(block, JsonParser.parseString(json).getAsJsonObject());
        sign.init(block, null);
        return (Sign) sign.api();
    }

    /** Табличка вне мира: текст из NBT ({@code front_text}, {@code back_text}, {@code is_waxed}). */
    static SignImpl unplaced(org.bukkit.Material type, java.util.Map<String, Object> nbt) {
        JsonObject o = new JsonObject();
        o.addProperty("hanging", type.getKey().getKey().endsWith("_hanging_sign"));
        o.addProperty("waxed", nbt.get("is_waxed") instanceof Number n && n.intValue() != 0);
        o.add("front", side(nbt.get("front_text")));
        o.add("back", side(nbt.get("back_text")));
        return new SignImpl(null, o);
    }

    private static JsonObject side(Object nbt) {
        java.util.Map<?, ?> from = nbt instanceof java.util.Map<?, ?> m ? m : java.util.Map.of();
        JsonObject o = new JsonObject();
        JsonArray lines = new JsonArray();
        if (from.get("messages") instanceof List<?> l) {
            for (Object line : l) {
                lines.add(GSON.serializeToTree(TileNbt.component(line)));
            }
        }
        o.add("lines", lines);
        o.addProperty("color", from.get("color") instanceof String s ? s : "black");
        o.addProperty("glowing", from.get("has_glowing_text") instanceof Number n && n.intValue() != 0);
        return o;
    }

    @Override
    java.util.Map<String, Object> collected() {
        java.util.Map<String, Object> out = nbt();
        if (block == null) {
            out.put("front_text", front.toNbt());
            out.put("back_text", back.toNbt());
            out.put("is_waxed", (byte) (waxed ? 1 : 0));
        }
        return out;
    }

    static Component parse(String json) {
        return GSON.deserialize(json);
    }

    static String json(Component c) {
        return GSON.serialize(c == null ? Component.empty() : c);
    }

    /** Одна сторона таблички. */
    final class SideImpl {
        final SignSide api = Stub.of(SignSide.class, this);
        private final List<Component> lines = new ArrayList<>(4);
        private DyeColor color;
        private boolean glowing;

        SideImpl(JsonObject o) {
            JsonArray l = o.getAsJsonArray("lines");
            for (int i = 0; i < 4; i++) {
                lines.add(i < l.size() ? GSON.deserializeFromTree(l.get(i)) : Component.empty());
            }
            color = DyeColor.valueOf(o.get("color").getAsString().toUpperCase(Locale.ROOT));
            glowing = o.get("glowing").getAsBoolean();
        }

        java.util.Map<String, Object> toNbt() {
            java.util.Map<String, Object> out = new java.util.LinkedHashMap<>();
            List<Object> messages = new ArrayList<>();
            lines.forEach(line -> messages.add(TileNbt.nbt(line)));
            out.put("messages", messages);
            out.put("color", color.name().toLowerCase(Locale.ROOT));
            out.put("has_glowing_text", (byte) (glowing ? 1 : 0));
            return out;
        }

        JsonObject toJson() {
            JsonObject o = new JsonObject();
            JsonArray l = new JsonArray();
            for (Component c : lines) {
                l.add(GSON.serializeToTree(c));
            }
            o.add("lines", l);
            o.addProperty("color", color.name().toLowerCase(Locale.ROOT));
            o.addProperty("glowing", glowing);
            return o;
        }

        public List<Component> lines() { return lines; }
        public Component line(int i) { return lines.get(i); }
        public void line(int i, Component c) {
            lines.set(i, c == null ? Component.empty() : c);
        }
        public String[] getLines() {
            String[] out = new String[4];
            for (int i = 0; i < 4; i++) out[i] = getLine(i);
            return out;
        }
        public String getLine(int i) { return LEGACY.serialize(lines.get(i)); }
        public void setLine(int i, String s) { line(i, s == null ? Component.empty() : LEGACY.deserialize(s)); }
        public boolean isGlowingText() { return glowing; }
        public void setGlowingText(boolean g) { glowing = g; }
        public DyeColor getColor() { return color; }
        public void setColor(DyeColor c) { color = c == null ? DyeColor.BLACK : c; }
    }

    // Лицевая сторона — устаревшие методы `Sign`, как в `CraftSign`.
    public List<Component> lines() { return front.lines(); }
    public Component line(int i) { return front.line(i); }
    public void line(int i, Component c) { front.line(i, c); }
    public String[] getLines() { return front.getLines(); }
    public String getLine(int i) { return front.getLine(i); }
    public void setLine(int i, String s) { front.setLine(i, s); }
    public boolean isGlowingText() { return front.isGlowingText(); }
    public void setGlowingText(boolean g) { front.setGlowingText(g); }
    public DyeColor getColor() { return front.getColor(); }
    public void setColor(DyeColor c) { front.setColor(c); }

    public boolean isEditable() { return !waxed; }
    public void setEditable(boolean e) { waxed = !e; }
    public boolean isWaxed() { return waxed; }
    public void setWaxed(boolean w) { waxed = w; }

    public SignSide getSide(Side side) {
        return (side == Side.BACK ? back : front).api;
    }

    public Side getInteractableSideFor(double x, double z) {
        String r = WorldImpl.request(block.getWorld(), "sign " + block.getX() + " " + block.getY() + " " + block.getZ()
                + " side " + x + " " + z);
        return "BACK".equals(r) ? Side.BACK : Side.FRONT;
    }

    public SignSide getTargetSide(Player p) {
        Location l = p.getLocation();
        return getSide(getInteractableSideFor(l.getX(), l.getZ()));
    }

    public UUID getAllowedEditorUniqueId() { return editor; }
    public void setAllowedEditorUniqueId(UUID id) { editor = id; }
    public Player getAllowedEditor() { return editor == null ? null : Bridge.server.getPlayer(editor); }

    /** Пишет снимок в мир; табличка исчезла — {@code false}, как у {@code CraftBlockEntityState}. */
    @Override
    public boolean update(boolean force, boolean physics) {
        // Блок, PDC и NBT — общим путём; затем текст: иначе слияние вернуло бы старый.
        if (!super.update(force, physics)) {
            return false;
        }
        if (block == null) {
            return true;
        }
        JsonObject o = new JsonObject();
        o.addProperty("waxed", waxed);
        o.add("front", front.toJson());
        o.add("back", back.toJson());
        String r = WorldImpl.request(block.getWorld(), "sign " + block.getX() + " " + block.getY() + " " + block.getZ()
                + "\n" + o);
        // Блок-сущности новой таблички до записи текста нет: метки пишутся повторно.
        Object tags = nbt().get("PublicBukkitValues");
        if ("1".equals(r) && tags != null) {
            WorldImpl.request(block.getWorld(), "data block " + block.getX() + " " + block.getY() + " " + block.getZ()
                    + " " + PdcImpl.Nbt.encode(java.util.Map.of("PublicBukkitValues", tags)));
        }
        return "1".equals(r);
    }

    @Override
    public String toString() {
        return "CraftSign{" + block + "}";
    }
}
