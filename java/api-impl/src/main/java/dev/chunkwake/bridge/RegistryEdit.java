package dev.chunkwake.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.JsonPrimitive;
import io.papermc.paper.plugin.lifecycle.event.handler.LifecycleEventHandler;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEventType;
import io.papermc.paper.registry.RegistryBuilder;
import io.papermc.paper.registry.RegistryBuilderFactory;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.TypedKey;
import io.papermc.paper.registry.event.RegistryComposeEvent;
import io.papermc.paper.registry.event.RegistryEntryAddEvent;
import io.papermc.paper.registry.event.RegistryEventProvider;
import io.papermc.paper.registry.event.WritableRegistry;
import io.papermc.paper.registry.event.type.RegistryEntryAddConfiguration;
import io.papermc.paper.registry.event.type.RegistryEntryAddEventType;
import io.papermc.paper.registry.tag.Tag;
import io.papermc.paper.registry.tag.TagKey;
import java.io.IOException;
import java.lang.reflect.Proxy;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Consumer;
import java.util.function.Predicate;
import java.util.logging.Level;
import java.util.logging.Logger;
import java.util.stream.Stream;

/**
 * {@code RegistryEvents.*.compose()} и {@code entryAdd()} (Paper
 * {@code PaperRegistryListenerManager}).
 *
 * <p>Обработчики регистрируются в {@code bootstrap}; после всех bootstrapper-ов
 * и до загрузки реестров ядром {@link #run} прогоняет их по JSON записей
 * датапака. Изменённые и новые записи уходят в Rust тем же видом, что и файлы
 * датапака ({@code data/<ns>/<реестр>/<имя>.json}), поэтому ядро и клиенты
 * узнают о них обычным путём.
 */
public final class RegistryEdit {

    private RegistryEdit() {}

    private static final Logger LOG = Logger.getLogger("Chunkwake");

    /** Обработчик {@code entryAdd} вместе с настройками. */
    static final class EntryAdd<T> implements RegistryEntryAddConfiguration<T> {
        final String registry;
        final LifecycleEventHandler<?> handler;
        Predicate<TypedKey<T>> filter = k -> true;
        int priority;
        boolean monitor;

        EntryAdd(String registry, LifecycleEventHandler<?> handler) {
            this.registry = registry;
            this.handler = handler;
        }

        @Override
        public RegistryEntryAddConfiguration<T> filter(Predicate<TypedKey<T>> predicate) {
            filter = predicate;
            return this;
        }

        @Override
        public RegistryEntryAddConfiguration<T> priority(int value) {
            priority = value;
            return this;
        }

        @Override
        public RegistryEntryAddConfiguration<T> monitor() {
            monitor = true;
            return this;
        }
    }

    private record Compose(String registry, Lifecycle.PriorityConfig<?> config) {}

    private static final List<EntryAdd<?>> ENTRY_ADD = new ArrayList<>();
    private static final List<Compose> COMPOSE = new ArrayList<>();

    /** Реестры, для которых есть построители записей (путь без namespace). */
    static final Set<String> EDITABLE =
            Set.of("enchantment", "painting_variant", "damage_type", "banner_pattern", "dialog");

    /** Тип {@code RegistryEvents.X.entryAdd()} (для провайдера в пакете paper-api). */
    @SuppressWarnings("unchecked")
    public static <T, B extends RegistryBuilder<T>> RegistryEntryAddEventType<T, B> entryAddType(
            RegistryEventProvider<?, ?> provider) {
        // Ключ спрашивается позже: paper-api зовёт нас из конструктора провайдера.
        return new RegistryEntryAddEventType<T, B>() {
            @Override
            public String name() {
                return "registry_entry_add";
            }

            @Override
            public RegistryEntryAddConfiguration<T> newHandler(
                    LifecycleEventHandler<? super RegistryEntryAddEvent<T, B>> handler) {
                return new EntryAdd<>(provider.registryKey().key().value(), handler);
            }
        };
    }

    /** Тип {@code RegistryEvents.X.compose()}. */
    public static <O extends io.papermc.paper.plugin.lifecycle.event.LifecycleEventOwner,
            E extends io.papermc.paper.plugin.lifecycle.event.LifecycleEvent>
            LifecycleEventType.Prioritizable<O, E> composeType(RegistryEventProvider<?, ?> provider) {
        return new Lifecycle.Prioritized<>("registry_compose", provider);
    }

    /** Приём регистрации из менеджера жизненного цикла; {@code false} — не наше. */
    static boolean register(Object configuration) {
        if (configuration instanceof EntryAdd<?> add) {
            warnUnsupported(add.registry);
            ENTRY_ADD.add(add);
            return true;
        }
        if (configuration instanceof Lifecycle.PriorityConfig<?> c && c.name().equals("registry_compose")) {
            String path = ((RegistryEventProvider<?, ?>) c.registry()).registryKey().key().value();
            warnUnsupported(path);
            COMPOSE.add(new Compose(path, c));
            return true;
        }
        return false;
    }

    private static void warnUnsupported(String registry) {
        if (!EDITABLE.contains(registry)) {
            Bridge.log(2, "registry events: реестр " + registry + " пока не меняется, обработчик пропущен");
        }
    }

    static boolean hasHandlers() {
        return !ENTRY_ADD.isEmpty() || !COMPOSE.isEmpty();
    }

    static void clear() {
        ENTRY_ADD.clear();
        COMPOSE.clear();
    }

    /** Итог прохода: файлы записей и теги в виде датапака. */
    static final class Result {
        final Map<String, JsonObject> files = new LinkedHashMap<>();
        /** Путь файла тега → что дописать. */
        final Map<String, Set<String>> tags = new LinkedHashMap<>();

        /** Каталоги распакованных паков плагинов по порядку. */
        List<String> packs = List.of();

        boolean isEmpty() {
            return files.isEmpty() && tags.isEmpty() && packs.isEmpty();
        }

        String json() {
            JsonObject out = new JsonObject();
            JsonObject f = new JsonObject();
            files.forEach(f::add);
            JsonObject t = new JsonObject();
            tags.forEach((path, values) -> {
                JsonArray a = new JsonArray();
                values.forEach(a::add);
                t.add(path, a);
            });
            out.add("files", f);
            out.add("tags", t);
            JsonArray p = new JsonArray();
            packs.forEach(p::add);
            out.add("packs", p);
            return out.toString();
        }
    }

    /**
     * Прогон обработчиков по каталогу данных. {@code extraTags} — теги из
     * {@code LifecycleEvents.TAGS} и датапаков плагинов: вид → тег → записи.
     */
    static Result run(Path dataRoot, Map<String, Map<String, List<String>>> extraTags) {
        Run run = new Run(dataRoot.resolve("data"), extraTags);
        for (String registry : EDITABLE.stream().sorted().toList()) {
            run.registry(registry);
        }
        for (var kind : extraTags.entrySet()) {
            for (var tag : kind.getValue().entrySet()) {
                // Теги предметов нужны ядру, только если на них ссылаются записи.
                if (kind.getKey().equals("item")
                        && !run.result.tags.containsKey(Run.file(tag.getKey(), "tags/item"))) {
                    continue;
                }
                run.tag(kind.getKey(), tag.getKey()).addAll(tag.getValue());
            }
        }
        return run.result;
    }

    private static final class Run {
        final Path data;
        final Map<String, Map<String, List<String>>> extraTags;
        final Result result = new Result();

        Run(Path data, Map<String, Map<String, List<String>>> extraTags) {
            this.data = data;
            this.extraTags = extraTags;
        }

        static String file(String id, String middle) {
            int colon = id.indexOf(':');
            return "data/" + id.substring(0, colon) + "/" + middle + "/" + id.substring(colon + 1) + ".json";
        }

        Set<String> tag(String kind, String id) {
            return result.tags.computeIfAbsent(file(id, "tags/" + kind), k -> new LinkedHashSet<>());
        }

        /** Записи реестра в порядке сетевых ID: сначала {@code minecraft}, затем прочие. */
        Map<String, JsonObject> load(String registry) {
            Map<String, JsonObject> out = new LinkedHashMap<>();
            if (!Files.isDirectory(data)) {
                return out;
            }
            try (Stream<Path> list = Files.list(data)) {
                List<Path> namespaces = list.filter(Files::isDirectory)
                        .sorted(Comparator.comparing((Path p) -> !p.getFileName().toString().equals("minecraft"))
                                .thenComparing(p -> p.getFileName().toString()))
                        .toList();
                for (Path ns : namespaces) {
                    Path dir = ns.resolve(registry);
                    if (!Files.isDirectory(dir)) {
                        continue;
                    }
                    Map<String, Path> files = new java.util.TreeMap<>();
                    try (Stream<Path> walk = Files.walk(dir)) {
                        walk.filter(p -> p.toString().endsWith(".json")).forEach(p -> {
                            String rel = dir.relativize(p).toString().replace('\\', '/');
                            files.put(rel.substring(0, rel.length() - 5), p);
                        });
                    }
                    for (var e : files.entrySet()) {
                        out.put(ns.getFileName() + ":" + e.getKey(),
                                JsonParser.parseString(Files.readString(e.getValue())).getAsJsonObject());
                    }
                }
            } catch (IOException e) {
                throw new java.io.UncheckedIOException(e);
            }
            return out;
        }

        void registry(String registry) {
            List<EntryAdd<?>> adds = ENTRY_ADD.stream()
                    .filter(a -> a.registry.equals(registry))
                    .sorted(Comparator.comparing((EntryAdd<?> a) -> a.monitor).thenComparingInt(a -> a.priority))
                    .toList();
            List<Compose> composes = COMPOSE.stream().filter(c -> c.registry().equals(registry)).toList();
            if (adds.isEmpty() && composes.isEmpty()) {
                return;
            }
            RegistryKey<?> key = RegistryBuilders.key(registry);
            Map<String, JsonObject> entries = load(registry);
            if (!adds.isEmpty()) {
                for (var e : entries.entrySet()) {
                    JsonObject changed = e.getValue().deepCopy();
                    entryAdd(registry, key, adds, e.getKey(), changed);
                    if (!changed.equals(e.getValue())) {
                        put(registry, e.getKey(), changed);
                        e.setValue(changed);
                    }
                }
            }
            for (Compose compose : composes) {
                compose(registry, key, adds, entries, compose);
            }
        }

        void put(String registry, String id, JsonObject json) {
            String problem = RegistryBuilders.missing(registry, json);
            if (problem != null) {
                LOG.severe("registry " + registry + ": запись " + id + " отброшена: " + problem);
                return;
            }
            result.files.put(file(id, registry), json);
        }

        @SuppressWarnings({"unchecked", "rawtypes"})
        void entryAdd(String registry, RegistryKey<?> key, List<EntryAdd<?>> adds, String id, JsonObject json) {
            TypedKey typed = TypedKey.create((RegistryKey) key, id);
            for (EntryAdd<?> add : adds) {
                try {
                    if (!((Predicate) add.filter).test(typed)) {
                        continue;
                    }
                    Object builder = RegistryBuilders.builder(registry, json);
                    RegistryEntryAddEvent event = event(RegistryEntryAddEvent.class, key, Map.of(
                            "builder", args -> builder,
                            "key", args -> typed));
                    ((LifecycleEventHandler) add.handler).run(event);
                } catch (Throwable t) {
                    LOG.log(Level.SEVERE, "registry " + registry + ": entryAdd для " + id + " не выполнен", t);
                }
            }
        }

        @SuppressWarnings({"unchecked", "rawtypes"})
        void compose(String registry, RegistryKey<?> key, List<EntryAdd<?>> adds,
                Map<String, JsonObject> entries, Compose compose) {
            RegistryBuilderFactory factory = new RegistryBuilderFactory() {
                @Override
                public RegistryBuilder empty() {
                    return (RegistryBuilder) RegistryBuilders.builder(registry, new JsonObject());
                }

                @Override
                public RegistryBuilder copyFrom(TypedKey from) {
                    JsonObject source = entries.get(from.key().asString());
                    if (source == null) {
                        throw new IllegalArgumentException("нет записи " + from.key().asString());
                    }
                    return (RegistryBuilder) RegistryBuilders.builder(registry, source.deepCopy());
                }
            };
            WritableRegistry writable = new WritableRegistry() {
                @Override
                public void registerWith(TypedKey typed, Consumer consumer) {
                    String id = typed.key().asString();
                    if (entries.containsKey(id)) {
                        throw new IllegalArgumentException("запись " + id + " уже есть в " + registry);
                    }
                    Object[] made = new Object[1];
                    consumer.accept(new RegistryBuilderFactory() {
                        @Override
                        public RegistryBuilder empty() {
                            made[0] = factory.empty();
                            return (RegistryBuilder) made[0];
                        }

                        @Override
                        public RegistryBuilder copyFrom(TypedKey from) {
                            made[0] = factory.copyFrom(from);
                            return (RegistryBuilder) made[0];
                        }
                    });
                    if (made[0] == null) {
                        throw new IllegalStateException("построитель записи " + id + " не был запрошен");
                    }
                    add(RegistryBuilders.json(made[0]), id);
                }

                @Override
                public void register(TypedKey typed, Consumer consumer) {
                    registerWith(typed, (Consumer<RegistryBuilderFactory>) f -> consumer.accept(f.empty()));
                }

                private void add(JsonObject json, String id) {
                    // Как Paper: новая запись тоже проходит `entryAdd`.
                    entryAdd(registry, key, adds, id, json);
                    entries.put(id, json);
                    put(registry, id, json);
                }
            };
            try {
                RegistryComposeEvent event = event(RegistryComposeEvent.class, key, Map.of(
                        "registry", args -> writable));
                ((LifecycleEventHandler) compose.config().handler()).run(event);
            } catch (Throwable t) {
                LOG.log(Level.SEVERE, "registry " + registry + ": compose не выполнен", t);
            }
        }

        /** Событие реестра: общие {@code getOrCreateTag} и {@code registryKey} плюс свои методы. */
        @SuppressWarnings("unchecked")
        <E> E event(Class<E> type, RegistryKey<?> key, Map<String, java.util.function.Function<Object[], Object>> own) {
            return (E) Proxy.newProxyInstance(RegistryEdit.class.getClassLoader(), new Class<?>[] {type},
                    (proxy, method, args) -> {
                        var mine = own.get(method.getName());
                        if (mine != null) {
                            return mine.apply(args);
                        }
                        return switch (method.getName()) {
                            case "getOrCreateTag" -> createTag((TagKey<?>) args[0]);
                            case "registryKey" -> key;
                            case "hashCode" -> System.identityHashCode(proxy);
                            case "equals" -> proxy == args[0];
                            case "toString" -> type.getSimpleName() + "[" + key + "]";
                            default -> throw new UnsupportedOperationException(method.getName());
                        };
                    });
        }

        /** Тег по ссылке: файл появится даже пустым, иначе клиент отвергнет запись. */
        @SuppressWarnings({"unchecked", "rawtypes"})
        Tag<?> createTag(TagKey<?> key) {
            String kind = key.registryKey().key().value();
            String id = key.key().asString();
            tag(kind, id);
            List<TypedKey<?>> values = new ArrayList<>();
            for (String value : extraTags.getOrDefault(kind, Map.of()).getOrDefault(id, List.of())) {
                if (!value.startsWith("#")) {
                    values.add(TypedKey.create((RegistryKey) key.registryKey(), value));
                }
            }
            return new Tags.KeySet((TagKey) key, List.copyOf(values));
        }
    }
}
