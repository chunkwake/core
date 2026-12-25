package dev.chunkwake.bridge;

import java.util.List;
import java.util.UUID;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Player;
import org.bukkit.event.Event;
import org.bukkit.event.HandlerList;
import org.bukkit.inventory.ItemStack;

/**
 * События Rust → плагины, описанные таблицей: номер ({@code live::Event}),
 * обработчик и списки слушателей, при которых Rust вообще шлёт событие.
 *
 * <p>Новое событие добавляется одной записью {@link #on} в классе своей
 * области; маска слушателей и разбор аргумента общие.
 */
final class EventTable {
    /** Слов в маске слушателей; совпадает с {@code LISTENER_WORDS} в Rust. */
    static final int WORDS = 8;
    private static final Entry[] ENTRIES = new Entry[62 + 64 * (WORDS - 1)];

    private EventTable() {}

    @FunctionalInterface
    interface Handler {
        /** Ответ для Rust: {@code c} — отмена, пусто — без изменений, остальное — по формату события. */
        String fire(Ctx c);
    }

    record Entry(Handler handler, HandlerList[] lists) {
        String fire(ChunkwakeServer server, UUID id, WorldImpl world, String arg) {
            String reply = handler.fire(new Ctx(server, id, world, arg));
            return reply == null ? "" : reply;
        }
    }

    static {
        PlayerEventTable.register();
        EntityEventTable.register();
        WorldEventTable.register();
        DamageEvents.register();
        MobEventTable.register();
        SmallEventTable.register();
        ConnectionEvents.register();
        TrialEventTable.register();
    }

    /** @param lists событие нужно, если слушатели есть хотя бы в одном списке; пусто — нужно всегда. */
    static void on(int kind, Handler handler, HandlerList... lists) {
        if (ENTRIES[kind] != null) {
            throw new IllegalStateException("событие " + kind + " описано дважды");
        }
        ENTRIES[kind] = new Entry(handler, lists);
    }

    static Entry get(int kind) {
        return kind >= 0 && kind < ENTRIES.length ? ENTRIES[kind] : null;
    }

    /** Дополняет слова маски битами событий таблицы ({@code Event::listener_bit}). */
    static void mask(long[] words) {
        for (int kind = 0; kind < ENTRIES.length; kind++) {
            Entry e = ENTRIES[kind];
            if (e == null || !wanted(e.lists)) {
                continue;
            }
            if (kind < 62) {
                words[0] |= 4L << kind;
            } else {
                words[1 + (kind - 62) / 64] |= 1L << (kind - 62) % 64;
            }
        }
    }

    private static boolean wanted(HandlerList[] lists) {
        if (lists.length == 0) {
            return true;
        }
        for (HandlerList l : lists) {
            if (l.getRegisteredListeners().length > 0) {
                return true;
            }
        }
        return false;
    }

    /** Аргумент события: поля через пробел, записи через {@code \n}. */
    static final class Ctx {
        final ChunkwakeServer server;
        /** Игрок события; нулевой — события без игрока. */
        final UUID id;
        final WorldImpl world;
        final String arg;
        private String[] lines;
        private String[] fields;

        Ctx(ChunkwakeServer server, UUID id, WorldImpl world, String arg) {
            this.server = server;
            this.id = id;
            this.world = world;
            this.arg = arg;
        }

        /** Поле первой строки; за концом — {@code "-"}. */
        String f(int i) {
            if (fields == null) {
                fields = line(0).split(" ");
            }
            return i < fields.length ? fields[i] : "-";
        }

        /** Строка аргумента; за концом — пусто. */
        String line(int i) {
            if (lines == null) {
                lines = arg.split("\n", -1);
            }
            return i < lines.length ? lines[i] : "";
        }

        int lines() {
            line(0);
            return lines.length;
        }

        int i(int field) { return Integer.parseInt(f(field)); }

        double d(int field) { return Double.parseDouble(f(field)); }

        float fl(int field) { return Float.parseFloat(f(field)); }

        boolean b(int field) { return f(field).equals("1"); }

        World world() { return world.api; }

        /** Блок из трёх полей подряд. */
        Block block(int field) { return world.api.getBlockAt(i(field), i(field + 1), i(field + 2)); }

        /** Точка из трёх полей подряд. */
        Location at(int field) { return new Location(world.api, d(field), d(field + 1), d(field + 2)); }

        BlockFace face(int field) { return BlockFace.valueOf(f(field).toUpperCase(java.util.Locale.ROOT)); }

        <E extends Enum<E>> E of(Class<E> type, int field) { return Enum.valueOf(type, f(field)); }

        /** Игрок события; {@code null} — уже вышел. */
        Player player() { return player(id.toString()); }

        Player player(String uuid) {
            PlayerImpl p = impl(uuid);
            return p == null ? null : p.api;
        }

        PlayerImpl impl() { return server.onlineImpl(id); }

        private PlayerImpl impl(String uuid) {
            return uuid.equals("-") ? null : server.onlineImpl(UUID.fromString(uuid));
        }

        /**
         * Сущность одним полем: {@code P:<uuid>} — игрок, {@code M:<id>:<вид>} —
         * моб, {@code E:<id>:<вид>:<uuid>} — остальное, {@code -} — нет.
         */
        Entity entity(int field) { return entity(f(field)); }

        Entity entity(String token) {
            if (token.isEmpty() || token.equals("-")) {
                return null;
            }
            // Снаряд со стрелком: `снаряд|стрелок` — самого снаряда могло уже не стать.
            int bar = token.indexOf('|');
            Entity shooter = bar < 0 ? null : entity(token.substring(bar + 1));
            if (bar >= 0) {
                token = token.substring(0, bar);
            }
            String[] t = token.split(":", 2);
            switch (t[0]) {
                case "P":
                    return player(t[1]);
                case "M": {
                    String[] m = t[1].split(":", 2);
                    return MobImpl.of(world, Integer.parseInt(m[0]), m[1]);
                }
                case "E": {
                    int a = t[1].indexOf(':');
                    int z = t[1].lastIndexOf(':');
                    String kind = t[1].substring(a + 1, z);
                    String key = kind.startsWith("minecraft:") ? kind.substring(10) : kind;
                    EntityType type = EntityType.fromName(key);
                    return NonMobImpl.wrap(world, Integer.parseInt(t[1].substring(0, a)), kind,
                            UUID.fromString(t[1].substring(z + 1)), type == null ? EntityType.UNKNOWN : type,
                            shooter);
                }
                default:
                    throw new IllegalArgumentException("сущность события: " + token);
            }
        }

        /** Стопка из целой строки аргумента; {@code -} или пусто — {@code null}. */
        ItemStack stack(int line) {
            String s = line(line);
            return s.isEmpty() || s.equals("-") ? null : StackImpl.parse(s);
        }

        /** То же, но пустая стопка вместо {@code null}. */
        ItemStack stackOrAir(int line) {
            ItemStack s = stack(line);
            return s == null ? ItemStack.empty() : s;
        }

        Component component(int line) {
            String s = line(line);
            return s.isEmpty() || s.equals("-") ? null : GsonComponentSerializer.gson().deserialize(s);
        }

        /** Вызывает событие; {@code true} — отменено. */
        boolean call(Event e) {
            server.api.getPluginManager().callEvent(e);
            return PluginManagerImpl.cancelled(e);
        }

        /** Событие, у которого из ответа есть только отмена. */
        String cancel(Event e) { return call(e) ? "c" : ""; }

        /** Блоки строки {@code x,y,z;x,y,z}. */
        List<Block> blocks(String s) {
            List<Block> out = new java.util.ArrayList<>();
            for (String p : s.split(";")) {
                String[] c = p.split(",");
                if (c.length == 3) {
                    out.add(world.api.getBlockAt(Integer.parseInt(c[0]), Integer.parseInt(c[1]), Integer.parseInt(c[2])));
                }
            }
            return out;
        }
    }

    /** Стопка строкой ответа; пустая — {@code -}. */
    static String line(ItemStack s) {
        return s == null || s.isEmpty() ? "-" : StackImpl.line(s);
    }

    static String json(Component c) {
        return GsonComponentSerializer.gson().serialize(c);
    }
}
