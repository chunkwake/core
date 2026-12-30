package dev.chunkwake.eventprobe;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.file.Path;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import java.util.jar.JarFile;
import org.bukkit.event.Event;
import org.bukkit.event.EventPriority;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Слушает все события paper-api сразу. На первое срабатывание класса пишет
 * {@code EVENTPROBE fired <класс>} и зовёт все его геттеры: исключение или
 * {@code null} там, где он не разрешён аннотацией, — {@code EVENTPROBE bad}.
 *
 * <p>{@code CHUNKWAKE_EVENT_PROBE=<подстрока>} сужает набор классов.
 * {@code /eventprobe} печатает сводку и счётчики, {@code /eventprobe bench} —
 * цену частых вызовов API ({@link ApiBench}), {@code /eventprobe check} —
 * поведение, на которое плагины полагаются молча ({@link ApiCheck}),
 * {@code /eventprobe save} и после перезапуска {@code /eventprobe loaded} —
 * что сохраняется вместе с сущностью ({@link PersistCheck}).
 */
public final class EventProbe extends JavaPlugin implements Listener {
    private final Map<Class<?>, AtomicLong> fired = new ConcurrentHashMap<>();
    private final Set<String> bad = ConcurrentHashMap.newKeySet();
    private int listening;

    @Override
    public void onEnable() {
        String only = System.getenv().getOrDefault("CHUNKWAKE_EVENT_PROBE", "");
        try {
            Path api = Path.of(Event.class.getProtectionDomain().getCodeSource().getLocation().toURI());
            try (JarFile jar = new JarFile(api.toFile())) {
                jar.stream().map(e -> e.getName())
                        .filter(n -> n.endsWith("Event.class"))
                        .map(n -> n.substring(0, n.length() - 6).replace('/', '.'))
                        .filter(n -> n.contains(only))
                        .forEach(this::listen);
            }
        } catch (Exception e) {
            throw new IllegalStateException(e);
        }
        getLogger().info("EVENTPROBE listening " + listening);
        if (System.getenv("CHUNKWAKE_LIMBO_PROBE") != null) {
            getServer().getPluginManager().registerEvents(
                    new LimboCheck(this, line -> getLogger().info("EVENTPROBE check " + line)), this);
        }
        if (System.getenv("CHUNKWAKE_PACK_PROBE") != null) {
            getServer().getPluginManager().registerEvents(
                    new PackCheck(line -> getLogger().info("EVENTPROBE check " + line)), this);
        }
        getServer().getCommandMap().register("eventprobe", new org.bukkit.command.Command("eventprobe") {
            @Override
            public boolean execute(org.bukkit.command.CommandSender sender, String label, String[] args) {
                if (args.length > 0 && args[0].equals("bench")) {
                    ApiBench.run(getServer(), line -> getLogger().info("EVENTPROBE bench " + line));
                    return true;
                }
                if (args.length > 0 && args[0].equals("check")) {
                    ApiCheck.run(EventProbe.this, line -> getLogger().info("EVENTPROBE check " + line));
                    return true;
                }
                if (args.length > 0 && args[0].equals("decor")) {
                    DecorCheck.run(line -> getLogger().info("EVENTPROBE check " + line), args.length > 1);
                    return true;
                }
                if (args.length > 1 && args[0].equals("see") && sender instanceof org.bukkit.entity.Player p) {
                    SeeCheck.run(EventProbe.this, p, args[1]);
                    return true;
                }
                if (args.length > 1 && args[0].equals("board") && sender instanceof org.bukkit.entity.Player p) {
                    BoardCheck.run(p, args[1]);
                    return true;
                }
                if (args.length > 1 && args[0].equals("win") && sender instanceof org.bukkit.entity.Player p) {
                    if (windows == null) {
                        windows = new WindowsCheck(EventProbe.this,
                                line -> getLogger().info("EVENTPROBE check " + line));
                    }
                    windows.run(p, args);
                    return true;
                }
                if (args.length > 0 && (args[0].equals("save") || args[0].equals("loaded"))) {
                    PersistCheck.run(EventProbe.this, args[0].equals("save"),
                            line -> getLogger().info("EVENTPROBE check " + line));
                    return true;
                }
                summary();
                return true;
            }
        });
    }

    private WindowsCheck windows;

    private void listen(String name) {
        try {
            Class<?> c = Class.forName(name, false, Event.class.getClassLoader());
            if (!Event.class.isAssignableFrom(c)) {
                return;
            }
            try {
                c.getDeclaredMethod("getHandlerList");
            } catch (NoSuchMethodException inherited) {
                return; // слушатель предка увидит и его
            }
            getServer().getPluginManager().registerEvent(c.asSubclass(Event.class), this, EventPriority.MONITOR,
                    (l, e) -> seen(e), this, false);
            listening++;
        } catch (Throwable t) {
            getLogger().warning("EVENTPROBE bad listen " + name + ": " + t);
        }
    }

    private void seen(Event e) {
        if (fired.computeIfAbsent(e.getClass(), k -> new AtomicLong()).incrementAndGet() != 1) {
            return;
        }
        String name = e.getClass().getSimpleName();
        getLogger().info("EVENTPROBE fired " + name);
        for (Method m : e.getClass().getMethods()) {
            if (m.getParameterCount() != 0 || Modifier.isStatic(m.getModifiers())
                    || m.getDeclaringClass() == Object.class || m.getReturnType() == void.class
                    || !(m.getName().startsWith("get") || m.getName().startsWith("is"))) {
                continue;
            }
            try {
                m.setAccessible(true);
                Object value = m.invoke(e);
                if (value == null && !nullable(m)) {
                    report(name + "." + m.getName() + " = null");
                }
            } catch (InvocationTargetException x) {
                report(name + "." + m.getName() + ": " + x.getCause());
            } catch (ReflectiveOperationException | RuntimeException x) {
                report(name + "." + m.getName() + ": " + x);
            }
        }
    }

    /** {@code org.jetbrains.annotations.Nullable} живёт только в байткоде, JSpecify — в типе. */
    private static boolean nullable(Method m) {
        for (var a : m.getAnnotatedReturnType().getAnnotations()) {
            if (a.annotationType().getSimpleName().equals("Nullable")) {
                return true;
            }
        }
        return !m.getDeclaringClass().isAnnotationPresent(org.jspecify.annotations.NullMarked.class);
    }

    private void report(String what) {
        if (bad.add(what)) {
            getLogger().warning("EVENTPROBE bad " + what);
        }
    }

    private void summary() {
        var names = new TreeSet<String>();
        fired.forEach((c, n) -> names.add(c.getSimpleName() + "=" + n.get()));
        getLogger().info("EVENTPROBE summary fired=" + names.size() + " bad=" + bad.size() + " " + names);
    }

    @Override
    public void onDisable() {
        summary();
        HandlerList.unregisterAll((org.bukkit.plugin.Plugin) this);
    }
}
