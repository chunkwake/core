package dev.chunkwake.bridge;

import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.bukkit.Location;
import org.bukkit.World;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntitySnapshot;
import org.bukkit.entity.EntityType;

/** {@link EntitySnapshot}: NBT сущности без её места и UUID. */
final class SnapshotImpl {
    /** Принадлежит самой сущности, а не её копии. */
    private static final Set<String> OWN = Set.of("UUID", "Pos", "Rotation", "Motion", "id", "Passengers",
            "WorldUUIDLeast", "WorldUUIDMost", "leash");

    final EntitySnapshot api = Stub.of(EntitySnapshot.class, this);
    private final EntityType type;
    private final Map<String, Object> tags = new LinkedHashMap<>();

    SnapshotImpl(EntityType type, Map<String, Object> nbt) {
        this.type = type;
        nbt.forEach((k, v) -> {
            if (!OWN.contains(k) && !k.startsWith("cw.")) {
                tags.put(k, v);
            }
        });
    }

    public EntityType getEntityType() { return type; }

    Map<String, Object> tags() { return tags; }

    public Entity createEntity(World world) { return createEntity(new Location(world, 0, 0, 0)); }

    public Entity createEntity(Location at) {
        if (at == null || at.getWorld() == null) {
            throw new IllegalArgumentException("location cannot be null");
        }
        Entity made = at.getWorld().spawnEntity(at, type);
        WorldImpl.request(at.getWorld(), "entity nbtset " + made.getEntityId() + " " + PdcImpl.Nbt.encode(tags));
        return made;
    }

    public String getAsString() {
        Map<String, Object> all = new LinkedHashMap<>();
        all.put("id", type.getKey().toString());
        all.putAll(tags);
        return snbt(all);
    }

    /** {@code NbtUtils}: строка, которую понимают {@code /summon} и {@code /data}. */
    static String snbt(Object v) {
        return switch (v) {
            case Map<?, ?> m -> {
                StringBuilder out = new StringBuilder("{");
                m.forEach((k, x) -> out.append(out.length() > 1 ? "," : "")
                        .append(((String) k).matches("[A-Za-z0-9._+-]+") ? k : quote((String) k))
                        .append(':').append(snbt(x)));
                yield out.append('}').toString();
            }
            case List<?> l -> l.stream().map(SnapshotImpl::snbt)
                    .collect(java.util.stream.Collectors.joining(",", "[", "]"));
            case byte[] a -> array("B;", java.util.stream.IntStream.range(0, a.length).mapToObj(i -> a[i] + "b"));
            case int[] a -> array("I;", java.util.Arrays.stream(a).mapToObj(Integer::toString));
            case long[] a -> array("L;", java.util.Arrays.stream(a).mapToObj(n -> n + "L"));
            case Byte b -> b + "b";
            case Short n -> n + "s";
            case Long n -> n + "L";
            case Float f -> f + "f";
            case Double d -> d + "d";
            case Integer i -> i.toString();
            default -> quote(v.toString());
        };
    }

    private static String array(String head, java.util.stream.Stream<String> items) {
        return items.collect(java.util.stream.Collectors.joining(",", "[" + head, "]"));
    }

    private static String quote(String s) {
        return '"' + s.replace("\\", "\\\\").replace("\"", "\\\"") + '"';
    }
}
