import java.io.IOException;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;

/** Запись агента. Живёт в загрузчике JDK, поэтому к ванили ходит отражением. */
public final class Trace {
    private static PrintWriter order;
    private static PrintWriter features;

    private Trace() {}

    static void open(String dir) {
        try {
            order = new PrintWriter(Files.newBufferedWriter(Path.of(dir, "order.txt")));
            features = new PrintWriter(Files.newBufferedWriter(Path.of(dir, "features.txt")));
        } catch (IOException e) {
            throw new IllegalStateException(e);
        }
        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            order.close();
            features.close();
        }));
    }

    static synchronized void fail(Throwable e) {
        order.println("error " + e);
        order.flush();
    }

    /** Начало {@code ChunkGenerator.applyBiomeDecoration}. */
    public static synchronized void chunk(Object level, Object chunk) {
        try {
            Object server = call(level, "getLevel");
            String dimension = call(server, "dimension").toString().replaceAll(".*:|]", "");
            Object pos = call(chunk, "getPos");
            String line = dimension + " " + call(pos, "x") + " " + call(pos, "z");
            order.println(line);
            order.flush();
            features.println("D " + line);
        } catch (ReflectiveOperationException e) {
            fail(e);
        }
    }

    /** Начало {@code Feature.place}. */
    public static synchronized void place(Object feature, Object random, Object pos) {
        try {
            Object source = random;
            if (source.getClass().getSimpleName().equals("WorldgenRandom")) {
                source = field(source, "randomSource");
            }
            String state = source.getClass().getSimpleName().equals("XoroshiroRandomSource")
                    ? Long.toHexString((Long) field(field(source, "randomNumberGenerator"), "seedLo"))
                    : "0";
            features.println("P " + call(pos, "getX") + " " + call(pos, "getY") + " " + call(pos, "getZ") + " " + state + " "
                    + feature.getClass().getSimpleName());
        } catch (ReflectiveOperationException e) {
            fail(e);
        }
    }

    /** Начало {@code WorldGenRegion.setBlock}. */
    public static synchronized void block(Object pos, Object state) {
        try {
            features.println("S " + call(pos, "getX") + " " + call(pos, "getY") + " " + call(pos, "getZ") + " " + state);
        } catch (ReflectiveOperationException e) {
            fail(e);
        }
    }

    private static Object call(Object target, String method) throws ReflectiveOperationException {
        var found = target.getClass().getMethod(method);
        found.setAccessible(true);
        return found.invoke(target);
    }

    private static Object field(Object target, String name) throws ReflectiveOperationException {
        Field found = target.getClass().getDeclaredField(name);
        found.setAccessible(true);
        return found.get(target);
    }
}
