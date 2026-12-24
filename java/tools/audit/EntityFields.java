import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;

/**
 * Таблица полей метаданных всех сущностей ванили: строка — тип (номер строки —
 * его id в реестре), место в списке — индекс поля, число — id сериализатора.
 * По ней бот {@code crates/bots} отключается от сервера так же, как клиент.
 *
 * <pre>java -cp "game-classes.jar;game-libs/*" tools/audit/EntityFields.java &lt;куда.json&gt;</pre>
 *
 * Мост в classpath не нужен: берутся настоящие классы игры.
 */
public class EntityFields {
    public static void main(String[] args) throws Exception {
        var out = System.out;
        Class.forName("net.minecraft.SharedConstants").getMethod("tryDetectVersion").invoke(null);
        Class.forName("net.minecraft.server.Bootstrap").getMethod("bootStrap").invoke(null);
        Class<?> accessor = Class.forName("net.minecraft.network.syncher.EntityDataAccessor");
        Class<?> serializer = Class.forName("net.minecraft.network.syncher.EntityDataSerializer");
        Method number = Class.forName("net.minecraft.network.syncher.EntityDataSerializers")
                .getMethod("getSerializedId", serializer);
        Class<?> type = Class.forName("net.minecraft.world.entity.EntityType");
        Method key = type.getMethod("getKey", type);
        Object registry = Class.forName("net.minecraft.core.registries.BuiltInRegistries")
                .getField("ENTITY_TYPE").get(null);
        Method typeId = Class.forName("net.minecraft.core.Registry").getMethod("getId", Object.class);
        var lines = new TreeMap<Integer, String>();
        for (Field f : Class.forName("net.minecraft.world.entity.EntityTypes").getFields()) {
            if (!Modifier.isStatic(f.getModifiers()) || f.getType() != type) {
                continue;
            }
            Type arg = ((ParameterizedType) f.getGenericType()).getActualTypeArguments()[0];
            var fields = new TreeMap<Integer, Integer>();
            for (Class<?> c = (Class<?>) arg; c != null; c = c.getSuperclass()) {
                for (Field d : c.getDeclaredFields()) {
                    if (d.getType() == accessor && Modifier.isStatic(d.getModifiers())) {
                        d.setAccessible(true);
                        Object a = d.get(null);
                        int id = (int) accessor.getMethod("id").invoke(a);
                        if (fields.put(id, (int) number.invoke(null, accessor.getMethod("serializer").invoke(a))) != null) {
                            throw new IllegalStateException(f.getName() + ": two fields " + id);
                        }
                    }
                }
            }
            if (fields.isEmpty() || !fields.lastKey().equals(fields.size() - 1)) {
                throw new IllegalStateException(f.getName() + ": gaps in " + fields);
            }
            lines.put((int) typeId.invoke(registry, f.get(null)),
                    "[\"" + key.invoke(null, f.get(null)) + "\", " + fields.values() + "]");
        }
        if (lines.lastKey() != lines.size() - 1) {
            throw new IllegalStateException("entity type ids have gaps");
        }
        var text = new StringBuilder("[\n");
        lines.values().forEach(line -> text.append("  ").append(line).append(",\n"));
        text.setLength(text.length() - 2);
        Files.writeString(Path.of(args[0]), text.append("\n]\n"));
        out.println(lines.size() + " entity types");
        System.exit(0);
    }
}
