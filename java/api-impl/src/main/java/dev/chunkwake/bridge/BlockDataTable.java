package dev.chunkwake.bridge;

import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.UncheckedIOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.zip.GZIPInputStream;
import org.bukkit.Material;

/**
 * Ванильные данные блоков для {@link BlockDataImpl}: свойства и их значения,
 * свет, прочные грани, коллизия, звуки, повороты, правила инструментов.
 * Читается из ресурса {@code chunkwake/blockdata.bin.gz}
 * (генератор — {@code java/tools/blockdata}).
 */
final class BlockDataTable {
    private BlockDataTable() {}

    /** Различные физические свойства состояния. */
    static final class Row {
        int emission;
        int flags;
        float hardness;
        int push;
        int color;
        /** Прочные грани по видам опоры FULL, CENTER, RIGID; биты — {@code Direction}. */
        final int[] sturdy = new int[3];
        /** Коллизия: по шесть чисел на коробку. */
        float[] boxes;

        boolean occludes() { return (flags & 1) != 0; }
        boolean requiresTool() { return (flags & 2) != 0; }
        boolean randomlyTicked() { return (flags & 4) != 0; }
        boolean replaceable() { return (flags & 8) != 0; }
    }

    /** Один блок: порядок свойств и номер состояния — как в ванили. */
    static class Def {
        String name;
        /** Интерфейс данных ({@code org.bukkit.block.data.type.Stairs}); {@code null} — только {@code BlockData}. */
        Class<?> iface;
        String[] props;
        String[][] values;
        int defaultState;
        float soundVolume;
        float soundPitch;
        final String[] sounds = new String[5];
        String item;
        float blastResistance;
        Row[] rows;
        short[] stateRow;
        /** Повороты на 90/180/270 и два отражения: сдвиг номера состояния. */
        short[][] transforms;
        /** Интерфейсы прокси: считаются один раз на блок. */
        Class<?>[] proxy;
        private net.minecraft.world.level.block.state.BlockState[] states;
        private Material material;

        /** Состояние по номеру: генератор плагина спрашивает его на каждый блок чанка. */
        net.minecraft.world.level.block.state.BlockState state(int index,
                java.util.function.Supplier<net.minecraft.world.level.block.state.BlockState> make) {
            var known = states;
            if (known == null) {
                // Гонка безвредна: второй поток лишь повторит поиск.
                known = new net.minecraft.world.level.block.state.BlockState[stateRow.length];
                states = known;
            }
            if (index < 0 || index >= known.length) {
                return make.get();
            }
            var state = known[index];
            if (state == null) {
                state = make.get();
                known[index] = state;
            }
            return state;
        }

        int prop(String prop) {
            for (int i = 0; i < props.length; i++) {
                if (props[i].equals(prop)) {
                    return i;
                }
            }
            return -1;
        }

        boolean allows(int prop, String value) {
            for (String v : values[prop]) {
                if (v.equals(value)) {
                    return true;
                }
            }
            return false;
        }

        int index(String[] state) {
            int index = 0;
            for (int i = 0; i < props.length; i++) {
                int at = 0;
                while (at < values[i].length && !values[i][at].equals(state[i])) {
                    at++;
                }
                if (at == values[i].length) {
                    return defaultState;
                }
                index = index * values[i].length + at;
            }
            return index;
        }

        String[] state(int index) {
            String[] out = new String[props.length];
            for (int i = props.length - 1; i >= 0; i--) {
                out[i] = values[i][index % values[i].length];
                index /= values[i].length;
            }
            return out;
        }

        Material material() {
            Material m = material;
            if (m == null) {
                // CE deceive-bukkit-material (config.yml, default: bricks).
                m = name.startsWith("craftengine:") ? Material.BRICKS : Material.matchMaterial(name);
                material = m = m == null ? Material.AIR : m;
            }
            return m;
        }

        /** Строка свойств состояния; у блока вне таблицы — {@code null}. */
        Row row(int state) {
            return rows == null || state >= stateRow.length ? null : rows[stateRow[state]];
        }
    }

    record Rule(String blocks, float speed, int correct) {}

    record Tool(float speed, List<Rule> rules) {}

    private static final class Data {
        final Map<String, Def> blocks = new HashMap<>(2048);
        final Map<String, Tool> tools = new HashMap<>();
        /** Тег → блоки. */
        final Map<String, java.util.Set<String>> tags = new HashMap<>();
    }

    private static final class Holder {
        static final Data DATA = load();
    }

    /** Блок по полному имени; нет в таблице — {@code null}. */
    static Def of(String name) {
        return Holder.DATA.blocks.get(name);
    }

    /** Блок вне ванильной таблицы (CraftEngine): свойства — какие пришли, любых значений. */
    static Def foreign(String name, String[] props) {
        Def def = new Def() {
            @Override
            boolean allows(int prop, String value) { return true; }
            @Override
            String[] state(int index) {
                String[] out = new String[this.props.length];
                java.util.Arrays.fill(out, "");
                return out;
            }
        };
        def.name = name;
        def.props = props;
        def.values = new String[props.length][0];
        return def;
    }

    static java.util.Collection<Def> all() {
        return Holder.DATA.blocks.values();
    }

    static Tool tool(String item) {
        return Holder.DATA.tools.get(item);
    }

    static boolean matches(String blocks, String block) {
        if (blocks.startsWith("#")) {
            java.util.Set<String> set = Holder.DATA.tags.get(blocks);
            return set != null && set.contains(block);
        }
        for (String b : blocks.split(" ")) {
            if (b.equals(block)) {
                return true;
            }
        }
        return false;
    }

    private static Data load() {
        InputStream raw = BlockDataTable.class.getResourceAsStream("/chunkwake/blockdata.bin.gz");
        if (raw == null) {
            throw new IllegalStateException("chunkwake: blockdata.bin.gz is missing");
        }
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(new GZIPInputStream(raw), 1 << 16))) {
            if (in.readInt() != 0x43574244) {
                throw new IOException("bad magic");
            }
            String[] strings = new String[in.readInt()];
            for (int i = 0; i < strings.length; i++) {
                strings[i] = in.readUTF();
            }
            Data data = new Data();
            Map<String, Class<?>> ifaces = new HashMap<>();
            for (int b = in.readInt(); b > 0; b--) {
                Def d = new Def();
                d.name = strings[in.readUnsignedShort()];
                String iface = strings[in.readUnsignedShort()];
                if (!iface.isEmpty()) {
                    d.iface = ifaces.computeIfAbsent(iface, BlockDataTable::load);
                }
                strings[in.readUnsignedShort()].length();
                int n = in.readUnsignedByte();
                d.props = new String[n];
                d.values = new String[n][];
                for (int i = 0; i < n; i++) {
                    d.props[i] = strings[in.readUnsignedShort()];
                    d.values[i] = new String[in.readUnsignedByte()];
                    for (int v = 0; v < d.values[i].length; v++) {
                        d.values[i][v] = strings[in.readUnsignedShort()];
                    }
                }
                int states = in.readInt();
                d.defaultState = in.readInt();
                d.soundVolume = in.readFloat();
                d.soundPitch = in.readFloat();
                for (int i = 0; i < 5; i++) {
                    d.sounds[i] = strings[in.readUnsignedShort()];
                }
                d.item = strings[in.readUnsignedShort()];
                d.blastResistance = in.readFloat();
                d.rows = new Row[in.readUnsignedShort()];
                for (int r = 0; r < d.rows.length; r++) {
                    Row row = new Row();
                    row.emission = in.readUnsignedByte();
                    row.flags = in.readUnsignedByte();
                    row.hardness = in.readFloat();
                    row.push = in.readUnsignedByte();
                    row.color = in.readInt();
                    for (int i = 0; i < 3; i++) {
                        row.sturdy[i] = in.readUnsignedByte();
                    }
                    row.boxes = new float[in.readUnsignedByte() * 6];
                    for (int i = 0; i < row.boxes.length; i++) {
                        row.boxes[i] = in.readFloat();
                    }
                    d.rows[r] = row;
                }
                d.stateRow = shorts(in, states);
                d.transforms = new short[5][];
                for (int op = 0; op < 5; op++) {
                    short[] t = shorts(in, states);
                    for (short s : t) {
                        if (s != 0) {
                            d.transforms[op] = t;
                            break;
                        }
                    }
                }
                data.blocks.put(d.name, d);
            }
            for (int i = in.readUnsignedShort(); i > 0; i--) {
                String item = strings[in.readUnsignedShort()];
                float speed = in.readFloat();
                List<Rule> rules = new ArrayList<>();
                for (int r = in.readUnsignedByte(); r > 0; r--) {
                    rules.add(new Rule(strings[in.readUnsignedShort()], in.readFloat(), in.readUnsignedByte()));
                }
                data.tools.put(item, new Tool(speed, rules));
            }
            for (int i = in.readUnsignedShort(); i > 0; i--) {
                String tag = strings[in.readUnsignedShort()];
                java.util.Set<String> set = new java.util.HashSet<>();
                for (int n = in.readUnsignedShort(); n > 0; n--) {
                    set.add(strings[in.readUnsignedShort()]);
                }
                data.tags.put(tag, set);
            }
            return data;
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }

    private static short[] shorts(DataInputStream in, int n) throws IOException {
        short[] out = new short[n];
        for (int i = 0; i < n; i++) {
            out[i] = in.readShort();
        }
        return out;
    }

    private static Class<?> load(String name) {
        // Вложенные имена в таблице не встречаются: все интерфейсы верхнего уровня.
        try {
            return Class.forName(name, false, org.bukkit.block.data.BlockData.class.getClassLoader());
        } catch (ClassNotFoundException e) {
            throw new IllegalStateException(e);
        }
    }
}
