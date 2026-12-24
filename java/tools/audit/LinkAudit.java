import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeModel;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.NewObjectInstruction;
import java.lang.classfile.instruction.TypeCheckInstruction;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.stream.Stream;

/**
 * Каких внутренних классов, методов и полей Minecraft и CraftBukkit не хватает
 * плагину: обходит его код от главного класса и ищет каждую ссылку в мосте.
 *
 * <pre>java tools/audit/LinkAudit.java &lt;каталог api&gt; &lt;server.jar&gt; &lt;плагин.jar&gt; &lt;главный класс&gt; [не заходить в пакет…]</pre>
 *
 * Каталог api — тот, что сервер распаковывает рядом с собой: в нём уже лежат
 * {@code game-classes.jar} и библиотеки.
 */
public final class LinkAudit {
    private static ClassLoader loader;
    private static final Map<String, Set<String>> MISSING = new TreeMap<>();

    public static void main(String[] args) throws Exception {
        Path api = Path.of(args[0]);
        List<URL> urls = new ArrayList<>();
        urls.add(api.resolve("chunkwake-api.jar").toUri().toURL());
        urls.add(api.resolve("game-classes.jar").toUri().toURL());
        for (String dir : List.of("game-libs", "libs", "via")) {
            if (!Files.isDirectory(api.resolve(dir))) {
                continue;
            }
            try (Stream<Path> jars = Files.list(api.resolve(dir)).sorted()) {
                for (Path jar : jars.filter(p -> p.toString().endsWith(".jar")).toList()) {
                    urls.add(jar.toUri().toURL());
                }
            }
        }
        urls.add(Path.of(args[1]).toUri().toURL());
        loader = new URLClassLoader(urls.toArray(URL[]::new), ClassLoader.getPlatformClassLoader());

        List<String> skip = new ArrayList<>();
        for (int i = 4; i < args.length; i++) {
            skip.add(args[i].replace('.', '/'));
        }
        try (JarFile plugin = new JarFile(args[2])) {
            ArrayDeque<String> queue = new ArrayDeque<>(List.of(args[3].replace('.', '/')));
            Set<String> seen = new HashSet<>(queue);
            while (!queue.isEmpty()) {
                String name = queue.poll();
                JarEntry entry = plugin.getJarEntry(name + ".class");
                if (entry == null) {
                    continue;
                }
                ClassModel model = ClassFile.of().parse(plugin.getInputStream(entry).readAllBytes());
                for (String used : visit(model)) {
                    if (skip.stream().noneMatch(used::startsWith) && seen.add(used)) {
                        queue.add(used);
                    }
                }
            }
        }
        MISSING.forEach((what, users) -> System.out.println(what + "   <- " + String.join(", ", users.stream().limit(3).toList())));
        System.out.println("missing: " + MISSING.size());
    }

    private static boolean internal(String owner) {
        return owner.startsWith("net/minecraft/") || owner.startsWith("com/mojang/")
                || owner.startsWith("org/bukkit/") || owner.startsWith("io/papermc/")
                || owner.startsWith("com/destroystokyo/");
    }

    /** Классы, на которые ссылается {@code model}; недостающее уходит в {@link #MISSING}. */
    private static Set<String> visit(ClassModel model) {
        Set<String> used = new TreeSet<>();
        String user = model.thisClass().asInternalName();
        model.superclass().ifPresent(c -> type(c.asInternalName(), user, used));
        model.interfaces().forEach(c -> type(c.asInternalName(), user, used));
        for (var method : model.methods()) {
            String at = user.substring(user.lastIndexOf('/') + 1) + "." + method.methodName().stringValue();
            CodeModel code = method.code().orElse(null);
            if (code == null) {
                continue;
            }
            for (var element : code) {
                switch (element) {
                    case InvokeInstruction i -> member(i.owner().asInternalName(), i.name().stringValue(),
                            i.type().stringValue(), true, at, used);
                    case FieldInstruction f -> member(f.owner().asInternalName(), f.name().stringValue(),
                            f.type().stringValue(), false, at, used);
                    case NewObjectInstruction n -> type(n.className().asInternalName(), at, used);
                    case TypeCheckInstruction c -> type(c.type().asInternalName(), at, used);
                    case java.lang.classfile.instruction.InvokeDynamicInstruction d -> {
                        for (var arg : d.bootstrapArgs()) {
                            if (arg instanceof java.lang.constant.DirectMethodHandleDesc h) {
                                String owner = h.owner().descriptorString();
                                member(owner.substring(1, owner.length() - 1), h.methodName(),
                                        h.lookupDescriptor(), !h.kind().toString().contains("ETTER"), at, used);
                            }
                        }
                    }
                    default -> { }
                }
            }
        }
        return used;
    }

    private static Class<?> type(String name, String user, Set<String> used) {
        if (name.startsWith("[")) {
            return null;
        }
        used.add(name);
        if (!internal(name)) {
            return null;
        }
        try {
            return Class.forName(name.replace('/', '.'), false, loader);
        } catch (Throwable missing) {
            MISSING.computeIfAbsent("class " + name + " (" + missing.getClass().getSimpleName() + ")",
                    k -> new TreeSet<>()).add(user);
            return null;
        }
    }

    private static void member(String owner, String name, String descriptor, boolean method, String user, Set<String> used) {
        Class<?> type = type(owner, user, used);
        if (type == null || method && type.isInterface() && name.equals("<init>")) {
            return;
        }
        String problem = null;
        try {
            if (!has(type, name, descriptor, method, new HashSet<>())) {
                problem = "";
            }
        } catch (Throwable broken) {
            problem = " (" + broken + ")";
        }
        if (problem != null) {
            MISSING.computeIfAbsent(owner + "." + name + descriptor + problem, k -> new TreeSet<>()).add(user);
        }
    }

    private static boolean has(Class<?> type, String name, String descriptor, boolean method, Set<Class<?>> seen) {
        if (type == null || !seen.add(type)) {
            return false;
        }
        if (method && name.equals("<init>")) {
            for (var c : type.getDeclaredConstructors()) {
                if (java.lang.invoke.MethodType.methodType(void.class, c.getParameterTypes()).descriptorString().equals(descriptor)) {
                    return true;
                }
            }
            return false;
        }
        if (method) {
            for (var m : type.getDeclaredMethods()) {
                if (m.getName().equals(name) && java.lang.invoke.MethodType.methodType(m.getReturnType(), m.getParameterTypes())
                        .descriptorString().equals(descriptor)) {
                    return true;
                }
            }
        } else {
            for (var f : type.getDeclaredFields()) {
                if (f.getName().equals(name) && f.getType().descriptorString().equals(descriptor)) {
                    return true;
                }
            }
        }
        for (Class<?> parent : type.getInterfaces()) {
            if (has(parent, name, descriptor, method, seen)) {
                return true;
            }
        }
        return has(type.isInterface() ? Object.class : type.getSuperclass(), name, descriptor, method, seen);
    }
}
