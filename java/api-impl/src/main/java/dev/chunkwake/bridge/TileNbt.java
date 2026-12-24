package dev.chunkwake.bridge;

import java.util.LinkedHashMap;
import java.util.Map;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.minecraft.nbt.CompoundTag;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.ItemStack;

/** Значения NBT блок-сущностей ↔ объекты API. */
final class TileNbt {
    private TileNbt() {}

    static final LegacyComponentSerializer LEGACY = LegacyComponentSerializer.legacySection();

    static Object nbt(Component component) {
        CompoundTag wrap = new CompoundTag();
        wrap.put("v", ItemNbtCodec.componentToTag(component));
        return ItemNbtCodec.compoundToMap(wrap).get("v");
    }

    static Component component(Object value) {
        if (value == null) {
            return null;
        }
        return ItemNbtCodec.tagToComponent(ItemNbtCodec.mapToCompound(Map.of("v", value)).get("v"));
    }

    /** Стопка из {@code {id,count,components}}; нет или пусто — воздух. */
    static ItemStack item(Object value) {
        if (!(value instanceof Map<?, ?> m) || !(m.get("id") instanceof String id)) {
            return new ItemStack(Material.AIR);
        }
        int count = m.get("count") instanceof Number n ? n.intValue() : 1;
        CompoundTag components = null;
        if (m.get("components") instanceof Map<?, ?> c) {
            @SuppressWarnings("unchecked")
            Map<String, Object> map = (Map<String, Object>) c;
            components = ItemNbtCodec.mapToCompound(map);
        }
        String line = ItemNbtCodec.lineFromComponents(id, count, components, null);
        ItemStack stack = line == null || line.isEmpty() ? null : StackImpl.parse(line);
        return stack == null ? new ItemStack(Material.AIR) : stack;
    }

    /** NBT стопки; воздух — {@code null}. */
    static Map<String, Object> item(ItemStack stack) {
        if (stack == null || stack.getType().isAir() || stack.getAmount() <= 0) {
            return null;
        }
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("id", stack.getType().getKey().toString());
        out.put("count", stack.getAmount());
        CompoundTag components = ItemNbtCodec.componentsFromLine(StackImpl.line(stack));
        Map<String, Object> map = ItemNbtCodec.compoundToMap(components);
        if (!map.isEmpty()) {
            out.put("components", map);
        }
        return out;
    }

    static org.bukkit.loot.LootTable lootTable(String key) {
        NamespacedKey id = NamespacedKey.fromString(key);
        return id == null ? null : Stub.of(org.bukkit.loot.LootTable.class, new Loot(id));
    }

    /** Таблица лута по имени: содержимое знает только Rust. */
    public record Loot(NamespacedKey key) {
        public NamespacedKey getKey() { return key; }

        /** {@code CraftLootTable.populateLoot}: случайные стопки без раскладки. */
        public java.util.Collection<org.bukkit.inventory.ItemStack> populateLoot(java.util.Random random,
                org.bukkit.loot.LootContext context) {
            var at = context.getLocation();
            long seed = random == null ? 0 : random.nextLong();
            String reply = WorldImpl.request(at.getWorld(), "blk loot " + at.getBlockX() + " " + at.getBlockY()
                    + " " + at.getBlockZ() + " " + key + " " + seed);
            java.util.List<org.bukkit.inventory.ItemStack> out = new java.util.ArrayList<>();
            for (String line : reply.split("\n")) {
                if (!line.isBlank() && !line.equals("-") && !line.equals("?")) {
                    out.add(StackImpl.parse(line));
                }
            }
            return out;
        }

        /** Стопки ложатся в случайные пустые слоты; лишнее пропадает, как у ванили. */
        public void fillInventory(org.bukkit.inventory.Inventory inventory, java.util.Random random,
                org.bukkit.loot.LootContext context) {
            java.util.List<Integer> free = new java.util.ArrayList<>();
            for (int i = 0; i < inventory.getSize(); i++) {
                var there = inventory.getItem(i);
                if (there == null || there.isEmpty()) {
                    free.add(i);
                }
            }
            java.util.Collections.shuffle(free, random == null ? new java.util.Random() : random);
            var slots = free.iterator();
            for (var stack : populateLoot(random, context)) {
                if (!slots.hasNext()) {
                    return;
                }
                inventory.setItem(slots.next(), stack);
            }
        }
    }
}
