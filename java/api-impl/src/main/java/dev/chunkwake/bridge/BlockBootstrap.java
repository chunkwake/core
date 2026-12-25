package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.stream.JsonReader;
import java.io.Reader;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderSet;
import net.minecraft.core.SimpleRegistry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;
import net.minecraft.tags.TagKey;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BooleanProperty;
import net.minecraft.world.level.block.state.properties.IntegerProperty;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.block.state.properties.StringProperty;
import net.minecraft.world.level.material.FluidState;

/**
 * Наполняет NMS-реестр блоков из настоящих данных генератора:
 * {@code reports/blocks.json} (id и значения свойств состояний) и
 * {@code data/minecraft/tags/block/**.json}.
 *
 * <p>Нужно плагинам, которые читают {@code BuiltInRegistries.BLOCK}
 * напрямую (CraftEngine, Orebfuscator), а не через {@code Server.getTag}.
 */
final class BlockBootstrap {
    private BlockBootstrap() {
    }

    static void load(Path dataDir) {
        if (dataDir == null) {
            return;
        }
        Path reports = dataDir.resolve("reports").resolve("blocks.json");
        if (!Files.isRegularFile(reports)) {
            Bridge.log(1, "blocks: blocks.json not found at " + reports);
            return;
        }
        int blockCount = 0;
        int stateCount = 0;
        try (Reader reader = Files.newBufferedReader(reports)) {
            // Потоком, а не деревом: дерево 7 МБ текста занимает в куче сотню.
            JsonReader json = new JsonReader(reader);
            // Сначала инициализируем Blocks (его <clinit> заводит заглушки
            // в реестре), затем очищаем реестр и наполняем реальными id.
            // Поля Blocks не final: linkBlocksFields подменит их ниже.
            try {
                Class.forName(Blocks.class.getName());
            } catch (Throwable broken) {
                Bridge.log(1, "blocks: Blocks init failed: " + broken);
            }
            // В Blocks.<clinit> уже лежат заглушки с id 0..N. Реальные id
            // начинаются с нуля, поэтому реестр нужно очистить, иначе
            // состояние с id 0 останется заглушкой air.
            Block.BLOCK_STATE_REGISTRY.clear();
            json.beginObject();
            while (json.hasNext()) {
                stateCount += readBlock(json, json.nextName());
                blockCount++;
            }
            linkBlocksFields();
            int tags = loadTags(dataDir);
            Bridge.log(2, "blocks: " + blockCount + " blocks, " + stateCount + " states, "
                    + tags + " tags");
        } catch (Throwable broken) {
            Bridge.log(1, "blocks: bootstrap failed: " + broken);
        }
    }

    /**
     * Один блок отчёта; возвращает число состояний. Генератор ванили сортирует
     * ключи, поэтому {@code properties} всегда идут раньше {@code states}.
     */
    private static int readBlock(JsonReader json, String name) throws java.io.IOException {
        Map<String, Property<?>> properties = Map.of();
        Property<?>[] keys = new Property<?>[0];
        Block block = createBlock(name);
        boolean blockEntity = isBlockEntityBlock(name);
        boolean air = isAir(name);
        List<BlockState> list = new ArrayList<>();
        BlockState defaultState = null;
        json.beginObject();
        while (json.hasNext()) {
            switch (json.nextName()) {
                case "properties" -> {
                    properties = parseProperties(name, JsonParser.parseReader(json).getAsJsonObject());
                    keys = properties.values().toArray(keys);
                }
                case "states" -> {
                    json.beginArray();
                    while (json.hasNext()) {
                        int id = -1;
                        boolean isDefault = false;
                        Comparable<?>[] values = new Comparable<?>[keys.length];
                        json.beginObject();
                        while (json.hasNext()) {
                            switch (json.nextName()) {
                                case "id" -> id = json.nextInt();
                                case "default" -> isDefault = json.nextBoolean();
                                case "properties" -> readValues(json, keys, values);
                                default -> json.skipValue();
                            }
                        }
                        json.endObject();
                        BlockState state = new BlockState(block, id, air, !air, blockEntity,
                                fluidOf(name), keys, values);
                        Block.BLOCK_STATE_REGISTRY.addMapping(state, id);
                        list.add(state);
                        if (defaultState == null || isDefault) {
                            defaultState = state;
                        }
                    }
                    json.endArray();
                }
                default -> json.skipValue();
            }
        }
        json.endObject();
        block.defineStates(list, defaultState, properties.values());
        BuiltInRegistries.BLOCK.register(Identifier.parse(name), block);
        return list.size();
    }

    /** Значения состояния — на места их свойств в {@code keys}. */
    private static void readValues(JsonReader json, Property<?>[] keys, Comparable<?>[] out)
            throws java.io.IOException {
        json.beginObject();
        while (json.hasNext()) {
            String name = json.nextName();
            String text = json.nextString();
            for (int i = 0; i < keys.length; i++) {
                if (keys[i].getName().equals(name)) {
                    out[i] = parseValue(keys[i], text);
                    break;
                }
            }
        }
        json.endObject();
        for (int i = 0; i < out.length; i++) {
            if (out[i] == null) {
                throw new java.io.IOException("нет значения свойства " + keys[i].getName());
            }
        }
    }

    /** Блок реестра: огонь должен остаться {@code FireBlock} (CraftEngine кастует). */
    static Block createBlock(String name) {
        if ("minecraft:fire".equals(name)) {
            return new FireBlock(name);
        }
        return new Block(name);
    }

    /**
     * Блоки с block entity (как {@code generated_block_entity} в Rust):
     * {@code reports/blocks.json} этого флага не содержит, а плагинам
     * (популяторы, {@code LimitedRegion.getTileEntities}) он нужен.
     */
    static boolean isBlockEntityBlock(String fullName) {
        if (fullName == null) {
            return false;
        }
        String name = fullName.startsWith("minecraft:")
                ? fullName.substring("minecraft:".length()) : fullName;
        if (name.endsWith("_shulker_box") || name.endsWith("_shelf")
                || name.endsWith("_sign") || name.endsWith("_banner")
                || name.endsWith("copper_golem_statue")) {
            return true;
        }
        return switch (name) {
            case "chest", "trapped_chest", "barrel", "brewing_stand", "hopper",
                    "dispenser", "dropper", "furnace", "blast_furnace", "smoker",
                    "lectern", "crafter", "decorated_pot", "chiseled_bookshelf",
                    "ender_chest", "beacon", "beehive", "bee_nest", "bell",
                    "comparator", "conduit", "daylight_detector", "enchanting_table",
                    "end_gateway", "end_portal", "jukebox", "spawner",
                    "sculk_catalyst", "sculk_sensor", "calibrated_sculk_sensor",
                    "sculk_shrieker", "creaking_heart", "potent_sulfur",
                    "trial_spawner", "vault", "campfire", "soul_campfire",
                    "moving_piston", "jigsaw", "structure_block", "test_block",
                    "test_instance_block", "command_block", "chain_command_block",
                    "repeating_command_block", "suspicious_sand", "suspicious_gravel",
                    "player_head", "player_wall_head", "skeleton_skull",
                    "skeleton_wall_skull", "wither_skeleton_skull",
                    "wither_skeleton_wall_skull", "zombie_head", "zombie_wall_head",
                    "creeper_head", "creeper_wall_head", "dragon_head",
                    "dragon_wall_head", "piglin_head", "piglin_wall_head" -> true;
            default -> {
                // Медные сундуки: exposed/weathered/oxidized/waxed_*.
                yield name.endsWith("_copper_chest") || name.equals("copper_chest");
            }
        };
    }

    /** Создаёт Property-объекты по секции {@code properties} из blocks.json. */
    private static Map<String, Property<?>> parseProperties(String blockName, JsonObject json) {
        Map<String, Property<?>> out = new LinkedHashMap<>();
        if (json == null) {
            return out;
        }
        for (Map.Entry<String, JsonElement> entry : json.entrySet()) {
            String name = entry.getKey();
            JsonElement value = entry.getValue();
            if (value == null || !value.isJsonArray()) {
                continue;
            }
            JsonArray array = value.getAsJsonArray();
            List<String> strings = new ArrayList<>(array.size());
            for (JsonElement element : array) {
                strings.add(element.getAsString());
            }
            if (strings.size() == 2 && strings.contains("true") && strings.contains("false")) {
                out.put(name, BooleanProperty.create(name));
            } else if (!strings.isEmpty() && strings.stream().allMatch(BlockBootstrap::isInteger)) {
                int min = strings.stream().mapToInt(Integer::parseInt).min().orElse(0);
                int max = strings.stream().mapToInt(Integer::parseInt).max().orElse(0);
                out.put(name, IntegerProperty.create(name, min, max));
            } else {
                out.put(name, StringProperty.create(name, strings));
            }
        }
        return out;
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static Comparable<?> parseValue(Property<?> property, String text) {
        return (Comparable<?>) ((Property) property).parseValue(text).orElse(null);
    }

    private static boolean isInteger(String value) {
        try {
            Integer.parseInt(value);
            return true;
        } catch (NumberFormatException ignored) {
            return false;
        }
    }

    /**
     * Связывает статические поля {@code Blocks} с полными блоками из реестра.
     * CraftEngine (и другие плагины) берёт {@code Blocks.NOTE_BLOCK} напрямую,
     * поэтому одного {@code BuiltInRegistries.BLOCK} недостаточно.
     */
    private static void linkBlocksFields() {
        for (Field field : Blocks.class.getDeclaredFields()) {
            if (field.getType() != Block.class || !Modifier.isStatic(field.getModifiers())) {
                continue;
            }
            String id = "minecraft:" + field.getName().toLowerCase(java.util.Locale.ROOT);
            Block real = BuiltInRegistries.BLOCK.getValue(Identifier.parse(id));
            if (real == null) {
                continue;
            }
            try {
                field.setAccessible(true);
                field.set(null, real);
            } catch (Throwable ignored) {
                // final-поле может быть защищено; реестр всё равно заполнен.
            }
        }
    }

    private static boolean isAir(String name) {
        return name.equals("minecraft:air") || name.equals("minecraft:cave_air")
                || name.equals("minecraft:void_air");
    }

    private static FluidState fluidOf(String name) {
        return name.equals("minecraft:water") || name.equals("minecraft:lava")
                ? FluidState.WATER : FluidState.EMPTY;
    }

    /** {@code data/minecraft/tags/block/**.json} → теги в реестре блоков. */
    private static int loadTags(Path dataDir) throws Exception {
        Path dir = dataDir.resolve("data").resolve("minecraft").resolve("tags")
                .resolve("block");
        if (!Files.isDirectory(dir)) {
            return 0;
        }
        Map<String, List<String>> raw = new LinkedHashMap<>();
        collect(dir, "", raw);
        int count = 0;
        for (String name : raw.keySet()) {
            Set<String> ids = resolve(raw, name, new HashSet<>());
            List<Holder<Block>> holders = new ArrayList<>(ids.size());
            for (String id : ids) {
                Block block = BuiltInRegistries.BLOCK.getValue(Identifier.parse(id));
                if (block != null) {
                    holders.add(new Holder.Reference<>(block,
                            ResourceKey.entryKey(Identifier.parse(id))));
                }
            }
            TagKey<Block> key = TagKey.create(
                    ResourceKey.createRegistryKey(Identifier.parse("block")),
                    Identifier.parse(name));
            if (BuiltInRegistries.BLOCK instanceof SimpleRegistry<?> registry) {
                @SuppressWarnings("unchecked")
                SimpleRegistry<Block> typed = (SimpleRegistry<Block>) registry;
                typed.registerTag(new HolderSet.Named<>(key, holders));
                count++;
            }
        }
        return count;
    }

    private static void collect(Path dir, String prefix, Map<String, List<String>> raw)
            throws Exception {
        try (var entries = Files.list(dir)) {
            for (Path path : entries.toList()) {
                String file = path.getFileName().toString();
                if (Files.isDirectory(path)) {
                    collect(path, prefix.isEmpty() ? file : prefix + "/" + file, raw);
                    continue;
                }
                if (!file.endsWith(".json")) {
                    continue;
                }
                String stem = file.substring(0, file.length() - 5);
                String id = "minecraft:" + (prefix.isEmpty() ? stem : prefix + "/" + stem);
                try (Reader reader = Files.newBufferedReader(path)) {
                    JsonObject json = JsonParser.parseReader(reader).getAsJsonObject();
                    JsonArray values = json.getAsJsonArray("values");
                    List<String> list = new ArrayList<>();
                    if (values != null) {
                        for (JsonElement value : values) {
                            if (value.isJsonPrimitive()) {
                                list.add(value.getAsString());
                            }
                        }
                    }
                    raw.put(id, list);
                }
            }
        }
    }

    private static Set<String> resolve(Map<String, List<String>> raw, String name,
            Set<String> visiting) {
        if (!visiting.add(name)) {
            return Set.of();
        }
        List<String> values = raw.get(name);
        Set<String> out = new LinkedHashSet<>();
        if (values != null) {
            for (String value : values) {
                if (value.startsWith("#")) {
                    String nested = value.substring(1);
                    if (!nested.contains(":")) {
                        nested = "minecraft:" + nested;
                    }
                    out.addAll(resolve(raw, nested, visiting));
                } else {
                    out.add(value.contains(":") ? value : "minecraft:" + value);
                }
            }
        }
        visiting.remove(name);
        return out;
    }
}
