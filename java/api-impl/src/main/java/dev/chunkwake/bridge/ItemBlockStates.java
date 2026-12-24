package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.nbt.CompoundTag;
import org.bukkit.Material;
import org.bukkit.block.BlockState;

/**
 * Состояние блока у предмета ({@code CraftMetaBlockState}): блок-сущность собирается
 * из {@code block_entity_data} и компонентов, которые она знает сама
 * ({@code BlockEntity.applyComponents}), и раскладывается обратно
 * ({@code collectImplicitComponents}/{@code removeComponentsFromTag}).
 */
final class ItemBlockStates {
    /** Компонент → ключ NBT блок-сущности, когда значения совпадают. */
    private static final Map<String, String> SAME = Map.of("lock", "lock", "banner_patterns", "patterns",
            "profile", "profile", "note_block_sound", "note_block_sound", "pot_decorations", "sherds",
            "bees", "bees", "sign_text_front", "front_text", "sign_text_back", "back_text");
    /** Всё, что хранит состояние блока, кроме имени предмета. */
    private static final List<String> OWNED = java.util.stream.Stream.concat(SAME.keySet().stream(),
            java.util.stream.Stream.of("block_entity_data", "container", "container_loot", "waxed")).toList();

    private ItemBlockStates() {
    }

    private static boolean known(String component, String entity) {
        return switch (component) {
            case "banner_patterns" -> entity.equals("banner");
            case "profile", "note_block_sound" -> entity.equals("skull");
            case "pot_decorations" -> entity.equals("decorated_pot");
            case "bees" -> entity.equals("beehive");
            case "sign_text_front", "sign_text_back", "waxed" -> entity.endsWith("sign");
            case "container_loot" -> loot(entity);
            case "container" -> container(entity);
            case "lock" -> entity.equals("beacon") || container(entity) && !entity.equals("decorated_pot")
                    && !entity.equals("campfire") && !entity.equals("shelf")
                    && !entity.equals("chiseled_bookshelf");
            default -> true;
        };
    }

    private static boolean loot(String entity) {
        return switch (entity) {
            case "chest", "trapped_chest", "barrel", "shulker_box", "dispenser", "dropper", "hopper", "crafter",
                    "decorated_pot" -> true;
            default -> false;
        };
    }

    private static boolean container(String entity) {
        return loot(entity) || switch (entity) {
            case "furnace", "blast_furnace", "smoker", "brewing_stand", "campfire", "chiseled_bookshelf",
                    "shelf" -> true;
            default -> false;
        };
    }

    /** Вид блок-сущности по блоку ({@code BlockEntityType}). */
    static String entity(Material type) {
        String key = type.getKey().getKey();
        if (key.endsWith("shulker_box")) return "shulker_box";
        if (key.endsWith("_banner")) return "banner";
        if (key.endsWith("_hanging_sign")) return "hanging_sign";
        if (key.endsWith("_sign")) return "sign";
        if (key.endsWith("_skull") || key.endsWith("_head")) return "skull";
        if (key.endsWith("campfire")) return "campfire";
        if (key.endsWith("command_block")) return "command_block";
        if (key.endsWith("copper_chest")) return "chest";
        if (key.endsWith("copper_golem_statue")) return "copper_golem_statue";
        if (key.endsWith("_shelf")) return "shelf";
        if (key.startsWith("suspicious_")) return "brushable_block";
        return switch (key) {
            case "bee_nest" -> "beehive";
            case "spawner" -> "mob_spawner";
            case "moving_piston" -> "piston";
            default -> key;
        };
    }

    static boolean has(Material type, StackImpl.Data data) {
        CompoundTag components = ItemWire.write(data);
        String entity = entity(type);
        for (String key : OWNED) {
            if (known(key, entity) && components.get("minecraft:" + key) != null) {
                return true;
            }
        }
        return false;
    }

    static void clear(Material type, StackImpl.Data data) {
        String entity = entity(type);
        for (String key : OWNED) {
            if (known(key, entity)) {
                data.extra.remove(key);
                ItemKinds.component(data, "minecraft:" + key, null);
            }
        }
    }

    /** Снимок непоставленного блока {@code block} с содержимым предмета. */
    @SuppressWarnings("unchecked")
    static BlockState read(org.bukkit.block.data.BlockData block, StackImpl.Data data) {
        String entity = entity(block.getMaterial());
        Map<String, Object> from = ItemNbtCodec.compoundToMap(ItemWire.write(data));
        Map<String, Object> nbt = new LinkedHashMap<>();
        if (from.get("minecraft:block_entity_data") instanceof Map<?, ?> m) {
            nbt.putAll((Map<String, Object>) m);
            nbt.keySet().removeAll(List.of("id", "x", "y", "z"));
        }
        from.forEach((name, value) -> {
            String key = name.startsWith("minecraft:") ? name.substring(10) : name;
            if (!known(key, entity)) {
                return;
            }
            switch (key) {
                case "custom_name" -> nbt.put(entity.equals("skull") ? "custom_name" : "CustomName", value);
                case "waxed" -> nbt.put("is_waxed", (byte) 1);
                case "container_loot" -> {
                    Map<?, ?> loot = (Map<?, ?>) value;
                    nbt.put("LootTable", loot.get("loot_table"));
                    if (loot.get("seed") instanceof Number seed && seed.longValue() != 0) {
                        nbt.put("LootTableSeed", seed.longValue());
                    }
                }
                case "container" -> container(nbt, entity, (List<?>) value);
                default -> {
                    if (SAME.containsKey(key)) {
                        nbt.put(SAME.get(key), value);
                    }
                }
            }
        });
        return BlockSnapshots.unplaced(block, nbt);
    }

    @SuppressWarnings("unchecked")
    private static void container(Map<String, Object> nbt, String entity, List<?> slots) {
        List<Object> items = new ArrayList<>();
        for (Object o : slots) {
            Map<?, ?> slot = (Map<?, ?>) o;
            if (!(slot.get("item") instanceof Map<?, ?> item) || !(slot.get("slot") instanceof Number at)) {
                continue;
            }
            Map<String, Object> entry = new LinkedHashMap<>((Map<String, Object>) item);
            if (entity.equals("decorated_pot")) {
                nbt.put("item", entry);
                return;
            }
            entry.put("Slot", at.byteValue());
            items.add(entry);
        }
        nbt.put("Items", items);
    }

    /** {@code setBlockState}: прежнее состояние предмета заменяется целиком. */
    @SuppressWarnings("unchecked")
    static void write(Material type, StackImpl.Data data, BlockSnapshots.Tile tile) {
        clear(type, data);
        String entity = entity(tile.getType());
        Map<String, Object> nbt = BlockSnapshots.Tile.copyMap(tile.collected());
        Map<String, Object> out = new LinkedHashMap<>();
        SAME.forEach((component, key) -> {
            if (known(component, entity)) {
                Object value = nbt.remove(key);
                if (value != null && !(value instanceof List<?> l && l.isEmpty())) {
                    out.put("minecraft:" + component, value);
                }
            }
        });
        Object name = nbt.remove(entity.equals("skull") ? "custom_name" : "CustomName");
        if (name != null) {
            out.put("minecraft:custom_name", name);
        }
        if (entity.endsWith("sign") && nbt.remove("is_waxed") instanceof Number waxed && waxed.intValue() != 0) {
            out.put("minecraft:waxed", new LinkedHashMap<String, Object>());
        }
        if (known("container_loot", entity)) {
            Object table = nbt.remove("LootTable");
            Object seed = nbt.remove("LootTableSeed");
            if (table != null) {
                Map<String, Object> loot = new LinkedHashMap<>();
                loot.put("loot_table", table);
                if (seed != null) {
                    loot.put("seed", seed);
                }
                out.put("minecraft:container_loot", loot);
            }
        }
        if (known("container", entity)) {
            List<Object> slots = new ArrayList<>();
            if (nbt.remove("item") instanceof Map<?, ?> item) {
                slots.add(slot(0, (Map<String, Object>) item));
            }
            if (nbt.remove("Items") instanceof List<?> items) {
                for (Object o : items) {
                    Map<String, Object> item = new LinkedHashMap<>((Map<String, Object>) o);
                    slots.add(slot(item.remove("Slot") instanceof Number n ? n.byteValue() & 255 : 0, item));
                }
            }
            if (!slots.isEmpty()) {
                out.put("minecraft:container", slots);
            }
        }
        if (!nbt.isEmpty()) {
            nbt.put("id", "minecraft:" + entity);
            out.put("minecraft:block_entity_data", nbt);
        }
        ItemWire.read(ItemNbtCodec.mapToCompound(out), data);
    }

    private static Map<String, Object> slot(int slot, Map<String, Object> item) {
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("slot", slot);
        out.put("item", item);
        return out;
    }
}
