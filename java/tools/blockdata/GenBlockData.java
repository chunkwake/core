// Генератор таблицы `api-impl/src/main/resources/chunkwake/blockdata.bin.gz`:
// всё, что `BlockData` берёт у ванили (свойства и их значения, свет, прочные
// грани, коллизия, звуки, инструменты, повороты). Запускается руками при смене
// версии игры; сервер и тесты читают только готовый файл.
//
//   javac -cp <game-classes.jar;game-libs/*;paper-api.jar;adventure…> -d out GenBlockData.java
//   java  -cp out;<то же> GenBlockData <выход> <каталог data генератора>
import java.io.DataOutputStream;
import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.zip.GZIPOutputStream;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Mirror;
import net.minecraft.world.level.block.Rotation;
import net.minecraft.world.level.block.SoundType;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.phys.AABB;

public final class GenBlockData {
    private static final Map<String, Integer> STRINGS = new LinkedHashMap<>();

    private static int str(String s) {
        return STRINGS.computeIfAbsent(s, k -> STRINGS.size());
    }

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        java.io.ByteArrayOutputStream body = new java.io.ByteArrayOutputStream();
        DataOutputStream out = new DataOutputStream(body);
        BlockPos zero = BlockPos.ZERO;
        EmptyBlockGetter empty = EmptyBlockGetter.INSTANCE;

        List<Block> blocks = new ArrayList<>();
        BuiltInRegistries.BLOCK.forEach(blocks::add);
        out.writeInt(blocks.size());
        for (Block block : blocks) {
            String name = BuiltInRegistries.BLOCK.getKey(block).toString();
            org.bukkit.Material material = org.bukkit.Material.matchMaterial(name);
            if (material == null) {
                throw new IllegalStateException("no Material for " + name);
            }
            Class<?> data = (Class<?>) org.bukkit.Material.class.getField("data").get(material);
            out.writeShort(str(name));
            out.writeShort(str(org.bukkit.block.data.BlockData.class.isAssignableFrom(data) ? data.getName() : ""));
            out.writeShort(str(block.getClass().getSimpleName()));
            List<Property<?>> props = new ArrayList<>(block.getStateDefinition().getProperties());
            out.writeByte(props.size());
            for (Property<?> p : props) {
                out.writeShort(str(p.getName()));
                List<?> values = new ArrayList<>(p.getPossibleValues());
                out.writeByte(values.size());
                for (Object v : values) {
                    out.writeShort(str(valueName(p, v)));
                }
            }
            List<BlockState> states = block.getStateDefinition().getPossibleStates();
            // Номер состояния — смешанная система счисления по свойствам; проверяем на месте.
            for (int i = 0; i < states.size(); i++) {
                if (index(states.get(i), props) != i) {
                    throw new IllegalStateException("state order " + name);
                }
            }
            out.writeInt(states.size());
            out.writeInt(index(block.defaultBlockState(), props));
            SoundType sound = block.defaultBlockState().getSoundType();
            out.writeFloat(sound.getVolume());
            out.writeFloat(sound.getPitch());
            out.writeShort(str(sound.getBreakSound().location().toString()));
            out.writeShort(str(sound.getStepSound().location().toString()));
            out.writeShort(str(sound.getPlaceSound().location().toString()));
            out.writeShort(str(sound.getHitSound().location().toString()));
            out.writeShort(str(sound.getFallSound().location().toString()));
            Item item = block.asItem();
            out.writeShort(str(BuiltInRegistries.ITEM.getKey(item).toString()));
            out.writeFloat(block.getExplosionResistance());

            // Свойства состояния: словарь различных кортежей и номера по состояниям.
            Map<String, Integer> dict = new LinkedHashMap<>();
            List<byte[]> rows = new ArrayList<>();
            int[] ref = new int[states.size()];
            for (int i = 0; i < states.size(); i++) {
                BlockState s = states.get(i);
                java.io.ByteArrayOutputStream row = new java.io.ByteArrayOutputStream();
                DataOutputStream r = new DataOutputStream(row);
                r.writeByte(s.getLightEmission());
                int flags = (s.canOcclude() ? 1 : 0)
                        | (s.requiresCorrectToolForDrops() ? 2 : 0)
                        | (s.isRandomlyTicking() ? 4 : 0)
                        | (s.canBeReplaced() ? 8 : 0);
                r.writeByte(flags);
                r.writeFloat(s.getDestroySpeed(empty, zero));
                r.writeByte(s.getPistonPushReaction().ordinal());
                r.writeInt(s.getMapColor(empty, zero).col);
                for (net.minecraft.world.level.block.SupportType type
                        : net.minecraft.world.level.block.SupportType.values()) {
                    int mask = 0;
                    for (Direction d : Direction.values()) {
                        if (s.isFaceSturdy(empty, zero, d, type)) {
                            mask |= 1 << d.ordinal();
                        }
                    }
                    r.writeByte(mask);
                }
                List<AABB> boxes = s.getCollisionShape(empty, zero).toAabbs();
                r.writeByte(boxes.size());
                for (AABB b : boxes) {
                    for (double v : new double[] {b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ}) {
                        r.writeFloat((float) v);
                    }
                }
                byte[] bytes = row.toByteArray();
                String key = java.util.Arrays.toString(bytes);
                Integer at = dict.get(key);
                if (at == null) {
                    at = rows.size();
                    dict.put(key, at);
                    rows.add(bytes);
                }
                ref[i] = at;
            }
            out.writeShort(rows.size());
            for (byte[] row : rows) {
                out.write(row);
            }
            for (int i : ref) {
                out.writeShort(i);
            }
            // Повороты и отражения: номер состояния-результата относительно исходного.
            for (int op = 0; op < 5; op++) {
                for (int i = 0; i < states.size(); i++) {
                    BlockState s = states.get(i);
                    BlockState t = op < 3 ? s.rotate(Rotation.values()[op + 1]) : s.mirror(Mirror.values()[op - 2]);
                    if (t.getBlock() != block) {
                        throw new IllegalStateException("rotate changed block " + name);
                    }
                    out.writeShort(index(t, props) - i);
                }
            }
        }
        tools(out, Path.of(args[1]), blocks);

        try (DataOutputStream file = new DataOutputStream(new GZIPOutputStream(Files.newOutputStream(Path.of(args[0]))))) {
            file.writeInt(0x43574244);
            file.writeInt(STRINGS.size());
            for (String s : STRINGS.keySet()) {
                file.writeUTF(s);
            }
            file.write(body.toByteArray());
        }
        System.out.println("blocks " + blocks.size() + ", bytes " + new File(args[0]).length());
        System.exit(0);
    }

    @SuppressWarnings("unchecked")
    private static <T extends Comparable<T>> String valueName(Property<T> p, Object v) {
        return p.getName((T) v);
    }

    private static int index(BlockState s, List<Property<?>> props) {
        int index = 0;
        for (Property<?> p : props) {
            List<?> values = new ArrayList<>(p.getPossibleValues());
            index = index * values.size() + values.indexOf(s.getValue(p));
        }
        return index;
    }

    /** Правила инструментов (компонент `tool`) и члены упомянутых в них тегов блоков. */
    private static void tools(DataOutputStream out, Path data, List<Block> blocks) throws Exception {
        Set<String> tags = new LinkedHashSet<>();
        // Компоненты предметов в ванили привязывает загрузка датапаков; берём выгрузку генератора.
        Map<String, com.google.gson.JsonObject> items = new LinkedHashMap<>();
        Path dir = data.resolveSibling("reports").resolve("minecraft/components/item");
        try (var list = Files.list(dir)) {
            for (Path file : list.sorted().toList()) {
                var components = com.google.gson.JsonParser.parseString(Files.readString(file))
                        .getAsJsonObject().getAsJsonObject("components");
                if (components.has("minecraft:tool")) {
                    String f = file.getFileName().toString();
                    items.put("minecraft:" + f.substring(0, f.length() - 5),
                            components.getAsJsonObject("minecraft:tool"));
                }
            }
        }
        out.writeShort(items.size());
        for (var item : items.entrySet()) {
            var tool = item.getValue();
            out.writeShort(str(item.getKey()));
            out.writeFloat(tool.has("default_mining_speed") ? tool.get("default_mining_speed").getAsFloat() : 1f);
            var rules = tool.getAsJsonArray("rules");
            out.writeByte(rules.size());
            for (var r : rules) {
                var rule = r.getAsJsonObject();
                var set = rule.get("blocks");
                String blocksOf;
                if (set.isJsonPrimitive()) {
                    blocksOf = set.getAsString();
                    if (blocksOf.startsWith("#")) {
                        tags.add(blocksOf.substring(1));
                    }
                } else {
                    StringBuilder b = new StringBuilder();
                    set.getAsJsonArray().forEach(e -> b.append(e.getAsString()).append(' '));
                    blocksOf = b.toString().trim();
                }
                out.writeShort(str(blocksOf));
                out.writeFloat(rule.has("speed") ? rule.get("speed").getAsFloat() : -1f);
                out.writeByte(rule.has("correct_for_drops") ? rule.get("correct_for_drops").getAsBoolean() ? 1 : 0 : 2);
            }
        }
        out.writeShort(tags.size());
        for (String tag : tags) {
            Set<String> ids = new LinkedHashSet<>();
            expand(data, tag, ids);
            out.writeShort(str("#" + tag));
            out.writeShort(ids.size());
            for (String id : ids) {
                out.writeShort(str(id));
            }
        }
    }

    private static final Map<String, String> CACHE = new HashMap<>();

    private static void expand(Path data, String tag, Set<String> into) throws Exception {
        int colon = tag.indexOf(':');
        Path file = data.resolve(tag.substring(0, colon)).resolve("tags/block").resolve(tag.substring(colon + 1) + ".json");
        var json = com.google.gson.JsonParser.parseString(Files.readString(file)).getAsJsonObject();
        for (var v : json.getAsJsonArray("values")) {
            String s = v.isJsonPrimitive() ? v.getAsString() : v.getAsJsonObject().get("id").getAsString();
            if (s.startsWith("#")) {
                expand(data, s.substring(1), into);
            } else {
                into.add(s);
            }
        }
    }
}
