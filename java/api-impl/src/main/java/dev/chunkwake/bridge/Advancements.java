package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Date;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.NamespacedKey;
import org.bukkit.advancement.Advancement;
import org.bukkit.advancement.AdvancementProgress;
import org.bukkit.advancement.AdvancementRequirement;
import org.bukkit.advancement.AdvancementRequirements;
import org.bukkit.inventory.ItemStack;

/** Достижения сервера: список один раз берётся у Rust ({@code srv advlist}). */
final class Advancements {
    private static volatile Map<String, Advancement> all;

    private Advancements() { }

    private static Map<String, Advancement> all() {
        Map<String, Advancement> now = all;
        if (now == null) {
            now = new LinkedHashMap<>();
            String json = Bridge.world("srv advlist");
            if (json.isBlank()) {
                return now;
            }
            for (JsonElement e : JsonParser.parseString(json).getAsJsonArray()) {
                JsonObject o = e.getAsJsonObject();
                String id = o.get("id").getAsString();
                NamespacedKey key = NamespacedKey.fromString(id);
                now.put(key.toString(), Stub.of(Advancement.class, new Impl(key, o)));
            }
            all = now;
        }
        return now;
    }

    /** Перезагрузка данных: список прочитается заново. */
    static void reset() { all = null; }

    static Advancement get(NamespacedKey key) { return all().get(key.toString()); }
    static java.util.Iterator<Advancement> iterator() { return List.copyOf(all().values()).iterator(); }

    static AdvancementProgress progress(PlayerImpl player, Advancement advancement) {
        java.util.Objects.requireNonNull(advancement, "advancement");
        return Stub.of(AdvancementProgress.class, new Progress(player, advancement));
    }

    private static List<String> strings(JsonElement array) {
        List<String> out = new ArrayList<>();
        ((JsonArray) array).forEach(e -> out.add(e.getAsString()));
        return java.util.Collections.unmodifiableList(out);
    }

    record Impl(NamespacedKey key, JsonObject json) {
        public NamespacedKey getKey() { return key; }
        public Collection<String> getCriteria() { return strings(json.get("criteria")); }

        public AdvancementRequirements getRequirements() {
            List<AdvancementRequirement> out = new ArrayList<>();
            json.getAsJsonArray("requirements").forEach(r ->
                    out.add(Stub.of(AdvancementRequirement.class, new Requirement(strings(r)))));
            return Stub.of(AdvancementRequirements.class, new Requirements(List.copyOf(out)));
        }

        public io.papermc.paper.advancement.AdvancementDisplay getDisplay() {
            return json.get("display") instanceof JsonObject d
                    ? Stub.of(io.papermc.paper.advancement.AdvancementDisplay.class, new Display(d)) : null;
        }

        public Component displayName() {
            var display = getDisplay();
            return display == null ? Component.text(key.toString()) : display.displayName();
        }

        public Advancement getParent() {
            return json.get("parent") instanceof JsonElement p && !p.isJsonNull() ? all().get(NamespacedKey.fromString(p.getAsString()).toString()) : null;
        }

        public Collection<Advancement> getChildren() {
            return all().values().stream().filter(a -> a.getParent() != null
                    && a.getParent().getKey().equals(key)).toList();
        }

        public Advancement getRoot() {
            Advancement at = all().get(key.toString());
            while (at.getParent() != null) {
                at = at.getParent();
            }
            return at;
        }

        @Override public boolean equals(Object o) { return o instanceof Impl i && i.key.equals(key); }
        @Override public int hashCode() { return key.hashCode(); }
        @Override public String toString() { return "Advancement[" + key + "]"; }
    }

    record Requirement(List<String> names) {
        public List<String> getRequiredCriteria() { return names; }
        public boolean isStrict() { return names.size() == 1; }
        @Override public String toString() { return names.toString(); }
    }

    record Requirements(List<AdvancementRequirement> list) {
        public List<AdvancementRequirement> getRequirements() { return list; }
    }

    record Display(JsonObject json) {
        private Component text(String name) {
            return GsonComponentSerializer.gson().deserializeFromTree(json.get(name));
        }

        public io.papermc.paper.advancement.AdvancementDisplay.Frame frame() {
            return switch (json.get("frame").getAsInt()) {
                case 1 -> io.papermc.paper.advancement.AdvancementDisplay.Frame.CHALLENGE;
                case 2 -> io.papermc.paper.advancement.AdvancementDisplay.Frame.GOAL;
                default -> io.papermc.paper.advancement.AdvancementDisplay.Frame.TASK;
            };
        }

        public Component title() { return text("title"); }
        public Component description() { return text("description"); }
        public ItemStack icon() { return StackImpl.parse(json.get("icon").getAsString() + " 1"); }
        public boolean doesShowToast() { return json.get("toast").getAsBoolean(); }
        public boolean doesAnnounceToChat() { return json.get("announce").getAsBoolean(); }
        public boolean isHidden() { return json.get("hidden").getAsBoolean(); }

        public NamespacedKey backgroundPath() {
            JsonElement b = json.get("background");
            return b == null || b.isJsonNull() ? null : NamespacedKey.fromString(b.getAsString());
        }

        /** {@code Advancement.decorateName}: заголовок в скобках с описанием по наведению. */
        public Component displayName() {
            var color = frame().color();
            Component hover = title().colorIfAbsent(color).appendNewline().append(description());
            return Component.text("[").append(title().hoverEvent(hover)).append(Component.text("]")).color(color);
        }

        // Старый `org.bukkit.advancement.AdvancementDisplay`.
        public String getTitle() { return LegacyComponentSerializer.legacySection().serialize(title()); }
        public String getDescription() { return LegacyComponentSerializer.legacySection().serialize(description()); }
        public ItemStack getIcon() { return icon(); }
        public boolean shouldShowToast() { return doesShowToast(); }
        public boolean shouldAnnounceChat() { return doesAnnounceToChat(); }
        public float getX() { return json.get("x").getAsFloat(); }
        public float getY() { return json.get("y").getAsFloat(); }
    }

    record Progress(PlayerImpl player, Advancement of) {
        private Map<String, Long> awarded() {
            Map<String, Long> out = new LinkedHashMap<>();
            for (String line : Bridge.world("srv adv " + player.id + " " + of.getKey()).split("\n")) {
                int tab = line.indexOf('\t');
                if (tab > 0) {
                    out.put(line.substring(0, tab), Long.parseLong(line.substring(tab + 1).trim()));
                }
            }
            return out;
        }

        public Advancement getAdvancement() { return of; }

        public boolean isDone() {
            var have = awarded().keySet();
            var all = of.getRequirements().getRequirements();
            return !all.isEmpty() && all.stream().allMatch(r ->
                    r.getRequiredCriteria().stream().anyMatch(have::contains));
        }

        private boolean change(String op, String criterion) {
            return of.getCriteria().contains(criterion) && "1".equals(Bridge.world("srv adv " + player.id
                    + " " + of.getKey() + " " + op + " " + criterion).trim());
        }

        public boolean awardCriteria(String criterion) { return change("grant", criterion); }
        public boolean revokeCriteria(String criterion) { return change("revoke", criterion); }

        public Date getDateAwarded(String criterion) {
            Long at = awarded().get(criterion);
            return at == null ? null : new Date(at);
        }

        public Collection<String> getRemainingCriteria() {
            var have = awarded().keySet();
            return of.getCriteria().stream().filter(c -> !have.contains(c)).toList();
        }

        public Collection<String> getAwardedCriteria() { return List.copyOf(awarded().keySet()); }
    }
}
