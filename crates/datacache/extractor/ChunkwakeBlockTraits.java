// Выгрузка свойств состояний блоков для API плагинов: `reports/block_traits.csv`,
// строка на id состояния:
// `флаги;цветКарты;прочность;взрывоустойчивость;поршень;группаЗвуков;контур`,
// контур — `getShape` пустого контекста (`x0 y0 z0 x1 y1 z1` через `|`).
// Флаги (биты): 0 solid, 1 горит от лавы, 2 заменяемый, 3 нужен инструмент,
// 4 есть коллизия, 5 непрозрачный, 6 душит, 7 источник редстоуна, 8 проводник,
// 9 блок-сущность, 10 случайные тики, 11 полный куб коллизии.
// Группы звуков — отдельными строками в начале: `S громкость тон break step place hit fall`,
// `-` вместо имени — звука нет. С 26.4 это реестр `block_sound_set`: у блока только ключ,
// а сами звуки лежат в данных рядом с отчётами.
//
// Только рефлексия и java.base, как у `ChunkwakeShapes`.

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public final class ChunkwakeBlockTraits {
    private static Method find(Class<?> owner, String name, Class<?>... args) throws Exception {
        for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
            try {
                Method m = c.getDeclaredMethod(name, args);
                m.setAccessible(true);
                return m;
            } catch (NoSuchMethodException ignored) {
                // выше по иерархии
            }
        }
        throw new NoSuchMethodException(owner.getName() + "." + name);
    }

    public static void main(String[] args) throws Exception {
        Class.forName("net.minecraft.SharedConstants").getMethod("tryDetectVersion").invoke(null);
        Class.forName("net.minecraft.server.Bootstrap").getMethod("bootStrap").invoke(null);
        Object registry = Class.forName("net.minecraft.world.level.block.Block")
                .getField("BLOCK_STATE_REGISTRY").get(null);
        Method size = registry.getClass().getMethod("size");
        Method byId = registry.getClass().getMethod("byId", int.class);
        Class<?> base = Class.forName("net.minecraft.world.level.block.state.BlockBehaviour$BlockStateBase");
        Class<?> behaviour = Class.forName("net.minecraft.world.level.block.state.BlockBehaviour");
        Class<?> block = Class.forName("net.minecraft.world.level.block.Block");
        Class<?> getter = Class.forName("net.minecraft.world.level.BlockGetter");
        Class<?> blockPos = Class.forName("net.minecraft.core.BlockPos");
        Object empty = Class.forName("net.minecraft.world.level.EmptyBlockGetter").getField("INSTANCE").get(null);
        Object zero = blockPos.getField("ZERO").get(null);

        Method getBlock = find(base, "getBlock");
        Method shape = find(base, "getShape", getter, blockPos);
        Method collision = find(base, "getCollisionShape", getter, blockPos);
        Method isSolid = find(base, "isSolid");
        Method ignited = find(base, "ignitedByLava");
        Method replaceable = find(base, "canBeReplaced");
        Method needsTool = find(base, "requiresCorrectToolForDrops");
        Method occlude = find(base, "canOcclude");
        Method suffocating = find(base, "isSuffocating", getter, blockPos);
        Method signal = find(base, "isSignalSource");
        Method conductor = find(base, "isRedstoneConductor", getter, blockPos);
        Method blockEntity = find(base, "hasBlockEntity");
        Method ticks = find(base, "isRandomlyTicking");
        Method mapColor = find(base, "getMapColor", getter, blockPos);
        Method destroy = find(base, "getDestroySpeed", getter, blockPos);
        Method piston = find(base, "getPistonPushReaction");
        Method sound = find(base, "getSounds");
        Method resistance = find(block, "getExplosionResistance");
        Field hasCollision = behaviour.getDeclaredField("hasCollision");
        hasCollision.setAccessible(true);
        Method toAabbs = find(Class.forName("net.minecraft.world.phys.shapes.VoxelShape"), "toAabbs");
        Class<?> aabb = Class.forName("net.minecraft.world.phys.AABB");
        String[] names = {"minX", "minY", "minZ", "maxX", "maxY", "maxZ"};
        Field[] f = new Field[6];
        for (int i = 0; i < 6; i++) {
            f[i] = aabb.getField(names[i]);
        }

        Path data = Path.of(args[0]).toAbsolutePath().getParent().getParent().resolve("data");
        Map<Object, Integer> sounds = new LinkedHashMap<>();
        List<String> soundLines = new ArrayList<>();
        int n = (Integer) size.invoke(registry);
        StringBuilder states = new StringBuilder(n * 48);
        for (int id = 0; id < n; id++) {
            Object state = byId.invoke(registry, id);
            Object b = getBlock.invoke(state);
            boolean full = boxes(toAabbs.invoke(collision.invoke(state, empty, zero)), f)
                    .equals("0.0 0.0 0.0 1.0 1.0 1.0");
            boolean[] flags = {
                (Boolean) isSolid.invoke(state), (Boolean) ignited.invoke(state),
                (Boolean) replaceable.invoke(state), (Boolean) needsTool.invoke(state),
                hasCollision.getBoolean(b), (Boolean) occlude.invoke(state),
                (Boolean) suffocating.invoke(state, empty, zero), (Boolean) signal.invoke(state),
                (Boolean) conductor.invoke(state, empty, zero), (Boolean) blockEntity.invoke(state),
                (Boolean) ticks.invoke(state), full
            };
            int bits = 0;
            for (int i = 0; i < flags.length; i++) {
                if (flags[i]) {
                    bits |= 1 << i;
                }
            }
            Object color = mapColor.invoke(state, empty, zero);
            Object key = ((Optional<?>) sound.invoke(state)).orElse(null);
            Object type = key == null ? "" : find(key.getClass(), "identifier").invoke(key).toString();
            Integer group = sounds.get(type);
            if (group == null) {
                group = sounds.size();
                sounds.put(type, group);
                soundLines.add("S " + soundLine(data, (String) type));
            }
            states.append(bits).append(';')
                    .append(color.getClass().getField("col").getInt(color)).append(';')
                    .append(destroy.invoke(state, empty, zero)).append(';')
                    .append(resistance.invoke(b)).append(';')
                    .append(((Enum<?>) piston.invoke(state)).name()).append(';')
                    .append(group).append(';')
                    .append(boxes(toAabbs.invoke(shape.invoke(state, empty, zero)), f))
                    .append('\n');
        }
        Files.writeString(Path.of(args[0]), String.join("\n", soundLines) + "\n" + states);
        System.exit(0);
    }

    private static String boxes(Object list, Field[] f) throws Exception {
        StringBuilder out = new StringBuilder();
        for (Object box : (List<?>) list) {
            if (out.length() > 0) {
                out.append('|');
            }
            for (int k = 0; k < 6; k++) {
                if (k > 0) {
                    out.append(' ');
                }
                out.append(f[k].getDouble(box));
            }
        }
        return out.toString();
    }

    /** Строка группы из `data/<ns>/block_sound_set/<путь>.json`. */
    private static String soundLine(Path data, String id) throws Exception {
        String json = "{}";
        if (!id.isEmpty()) {
            String[] name = id.split(":", 2);
            json = Files.readString(data.resolve(name[0]).resolve("block_sound_set").resolve(name[1] + ".json"));
        }
        StringBuilder out = new StringBuilder();
        out.append(Float.parseFloat(field(json, "volume", "1.0"))).append(' ')
                .append(Float.parseFloat(field(json, "pitch", "1.0")));
        for (String kind : new String[] {"break", "step", "place", "hit", "fall"}) {
            out.append(' ').append(field(json, kind + "_sound", "-"));
        }
        return out.toString();
    }

    /** Поле JSON: число, строка или звук объектом ({@code {"sound_id": …}}). */
    private static String field(String json, String name, String fallback) {
        Matcher m = Pattern.compile("\"" + name + "\"\\s*:\\s*(?:\\{\\s*\"sound_id\"\\s*:\\s*)?\"?([^\",}\\s]+)").matcher(json);
        return m.find() ? m.group(1) : fallback;
    }
}
