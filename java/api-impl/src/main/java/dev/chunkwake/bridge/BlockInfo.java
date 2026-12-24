package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.bukkit.util.BoundingBox;

/**
 * Неизменные свойства состояния блока из Rust ({@code blockinfo}): коробки
 * коллизии и контура, флаги {@code BlockState}, группа звуков. Кэш по строке
 * состояния — лучи и геттеры блока не ходят в Rust повторно.
 */
record BlockInfo(List<BoundingBox> collision, List<BoundingBox> outline, int flags, int mapColor,
        float hardness, float resistance, String piston, String[] sound) {
    static final int SOLID = 1, BURNABLE = 1 << 1, REPLACEABLE = 1 << 2, NEEDS_TOOL = 1 << 3,
            COLLIDABLE = 1 << 4, OCCLUDING = 1 << 5, SUFFOCATING = 1 << 6, SIGNAL = 1 << 7,
            CONDUCTOR = 1 << 8, BLOCK_ENTITY = 1 << 9, RANDOM_TICKS = 1 << 10, FULL = 1 << 11;

    private static final Map<String, BlockInfo> CACHE = new ConcurrentHashMap<>();

    boolean is(int flag) {
        return (flags & flag) != 0;
    }

    static BlockInfo of(String state) {
        BlockInfo cached = CACHE.get(state);
        if (cached != null) {
            return cached;
        }
        String reply = Bridge.world("blockinfo " + state);
        BlockInfo info = parse(reply);
        if (!reply.isEmpty()) {
            CACHE.put(state, info);
        }
        return info;
    }

    /** {@code коробки\nсвойства\nзвуки}; пустой ответ — воздух. */
    static BlockInfo parse(String reply) {
        String[] lines = reply.split("\n", -1);
        List<BoundingBox> collision = boxes(lines[0]);
        String[] t = lines.length > 1 ? lines[1].split(";", -1) : new String[0];
        if (t.length < 7) {
            // Старый кэш без block_traits.csv: контур = коллизия.
            int flags = collision.isEmpty() ? 0 : SOLID | COLLIDABLE;
            return new BlockInfo(collision, collision, flags, 0, 0, 0, "PUSH_PULL", new String[0]);
        }
        return new BlockInfo(collision, boxes(t[6]), Integer.parseInt(t[0]), Integer.parseInt(t[1]),
                Float.parseFloat(t[2]), Float.parseFloat(t[3]), t[4],
                lines.length > 2 && !lines[2].isEmpty() ? lines[2].split(" ") : new String[0]);
    }

    private static List<BoundingBox> boxes(String text) {
        if (text.isEmpty()) {
            return List.of();
        }
        List<BoundingBox> out = new ArrayList<>(1);
        for (String box : text.split("\\|")) {
            String[] v = box.split(" ");
            out.add(new BoundingBox(Double.parseDouble(v[0]), Double.parseDouble(v[1]), Double.parseDouble(v[2]),
                    Double.parseDouble(v[3]), Double.parseDouble(v[4]), Double.parseDouble(v[5])));
        }
        return List.copyOf(out);
    }
}
