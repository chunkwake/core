package dev.chunkwake.bridge;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import io.papermc.paper.datapack.Datapack;
import io.papermc.paper.datapack.DatapackRegistrar;
import io.papermc.paper.datapack.DatapackSource;
import io.papermc.paper.datapack.DiscoveredDatapack;
import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.lifecycle.event.registrar.ReloadableRegistrarEvent;
import io.papermc.paper.tag.PostFlattenTagRegistrar;
import io.papermc.paper.tag.PreFlattenTagRegistrar;
import java.io.IOException;
import java.io.Reader;
import java.net.URI;
import java.nio.file.FileSystemAlreadyExistsException;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import java.util.stream.Stream;
import net.kyori.adventure.text.Component;
import org.bukkit.FeatureFlag;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Tag;

/**
 * Теги блоков и предметов для {@code Server.getTag}.
 *
 * Ванильные теги держит Rust (уже раскрытые, запрос {@code tag block|item имя}).
 * Поверх них — теги из датапаков, которые плагины объявили через
 * {@code LifecycleEvents.DATAPACK_DISCOVERY}: как в ванили, файл без
 * {@code "replace": true} дополняет одноимённый тег, а не заменяет его.
 * Датапак целиком (рецепты, функции) не применяется — только теги, их
 * плагины читают из своих настроек ({@code #c:ores} у Veinminer).
 */
final class Tags {

    private Tags() {}

    /** Записи тегов из датапаков: {@code "block"|"item"} → имя → записи как в файле. */
    private static final Map<String, Map<String, PackTag>> PACKS = new ConcurrentHashMap<>();
    private static final Map<String, DiscoveredDatapack> DISCOVERED = new ConcurrentHashMap<>();
    /** Корни включённых паков в порядке обнаружения. */
    private static final Map<String, Path> ROOTS = Collections.synchronizedMap(new LinkedHashMap<>());
    private static final Map<String, Set<String>> RESOLVED = new ConcurrentHashMap<>();

    private record PackTag(boolean replace, List<String> values) {}

    /** Записи тегов из паков и {@code TAGS} для реестров ядра: вид → тег → записи. */
    static Map<String, Map<String, List<String>>> packValues(Set<String> registries) {
        Map<String, Map<String, List<String>>> out = new LinkedHashMap<>();
        PACKS.forEach((kind, tags) -> {
            if (registries.contains(kind) || kind.equals("item")) {
                Map<String, List<String>> named = new LinkedHashMap<>();
                tags.forEach((name, tag) -> named.put(name, tag.values()));
                out.put(kind, named);
            }
        });
        return out;
    }

    /** {@code Server.getTag}: только реестры блоков и предметов, значения — {@link Material}. */
    static <T extends Keyed> Tag<T> get(String registry, NamespacedKey key, Class<T> clazz) {
        String kind = kind(registry);
        if (kind == null) {
            return new SimpleTag<>(key, Collections.emptySet());
        }
        Set<String> ids = resolve(kind, key.toString(), new HashSet<>());
        if (ids == null) {
            return new SimpleTag<>(key, Collections.emptySet());
        }
        Set<T> values = new LinkedHashSet<>();
        for (String id : ids) {
            T value = convert(id, clazz);
            if (value != null) {
                values.add(value);
            }
        }
        return new SimpleTag<>(key, Collections.unmodifiableSet(values));
    }

    private static String kind(String registry) {
        return switch (registry) {
            case Tag.REGISTRY_BLOCKS -> "block";
            case Tag.REGISTRY_ITEMS -> "item";
            case Tag.REGISTRY_ENTITY_TYPES -> "entity_type";
            case Tag.REGISTRY_FLUIDS -> "fluid";
            case Tag.REGISTRY_GAME_EVENTS -> "game_event";
            default -> null;
        };
    }

    /** {@code Server.getTags}: все теги реестра Bukkit. */
    static <T extends Keyed> List<Tag<T>> all(String registry, Class<T> clazz) {
        String kind = kind(registry);
        List<Tag<T>> out = new ArrayList<>();
        for (String name : kind == null ? Set.<String>of() : names(kind)) {
            out.add(get(registry, NamespacedKey.fromString(name), clazz));
        }
        return out;
    }

    /** Имена тегов реестра: ванильные и из датапаков плагинов. */
    private static Set<String> names(String kind) {
        Set<String> out = new LinkedHashSet<>();
        int seen = 0;
        while (true) {
            String part = Registries.world("tags " + kind + " " + seen);
            if (part.isEmpty()) {
                break;
            }
            for (String name : part.split("\n")) {
                if (!name.isEmpty()) {
                    out.add(name);
                    seen++;
                }
            }
        }
        out.addAll(PACKS.getOrDefault(kind, Map.of()).keySet());
        return out;
    }

    /** {@code Registry.hasTag}. */
    static boolean has(io.papermc.paper.registry.tag.TagKey<?> key) {
        return resolve(kind(key.registryKey()), key.key().asString(), new HashSet<>()) != null;
    }

    /** {@code Registry.getTag}; {@code null} — тега нет. */
    static <T extends Keyed> io.papermc.paper.registry.tag.Tag<T> of(
            io.papermc.paper.registry.tag.TagKey<T> key) {
        Set<String> ids = resolve(kind(key.registryKey()), key.key().asString(), new HashSet<>());
        if (ids == null) {
            return null;
        }
        List<io.papermc.paper.registry.TypedKey<T>> values = new ArrayList<>(ids.size());
        for (String id : ids) {
            values.add(io.papermc.paper.registry.TypedKey.create(key.registryKey(), id));
        }
        return new KeySet<>(key, List.copyOf(values));
    }

    /** {@code Registry.getTags}. */
    static <T extends Keyed> List<io.papermc.paper.registry.tag.Tag<T>> of(
            io.papermc.paper.registry.RegistryKey<T> registry) {
        List<io.papermc.paper.registry.tag.Tag<T>> out = new ArrayList<>();
        for (String name : names(kind(registry))) {
            out.add(of(io.papermc.paper.registry.tag.TagKey.create(registry, name)));
        }
        return out;
    }

    /** Тег реестра Paper ({@code NamedRegistryKeySetImpl}). */
    record KeySet<T extends Keyed>(io.papermc.paper.registry.tag.TagKey<T> tagKey,
            List<io.papermc.paper.registry.TypedKey<T>> values) implements io.papermc.paper.registry.tag.Tag<T> {
        @Override public io.papermc.paper.registry.RegistryKey<T> registryKey() {
            return tagKey.registryKey();
        }

        @Override public java.util.Collection<T> resolve(org.bukkit.Registry<T> registry) {
            List<T> out = new ArrayList<>(values.size());
            for (var key : values) {
                T value = registry.get(key);
                if (value != null) {
                    out.add(value);
                }
            }
            return Collections.unmodifiableList(out);
        }

        @Override public boolean contains(io.papermc.paper.registry.TypedKey<T> value) {
            return values.contains(value);
        }
    }

    @SuppressWarnings("unchecked")
    private static <T> T convert(String id, Class<T> clazz) {
        if (clazz == Material.class) {
            return clazz.cast(Material.matchMaterial(id));
        }
        if (clazz == org.bukkit.entity.EntityType.class) {
            String name = id.contains(":") ? id.substring(id.indexOf(':') + 1) : id;
            try {
                return clazz.cast(org.bukkit.entity.EntityType.valueOf(
                        name.toUpperCase(java.util.Locale.ROOT)));
            } catch (IllegalArgumentException ignored) {
                return null;
            }
        }
        NamespacedKey key = NamespacedKey.fromString(id);
        if (clazz == org.bukkit.Fluid.class) {
            return (T) org.bukkit.Registry.FLUID.get(key);
        }
        if (clazz == org.bukkit.GameEvent.class) {
            return (T) org.bukkit.Registry.GAME_EVENT.get(key);
        }
        return null;
    }

    /** Состав тега с раскрытыми вложенными; {@code null} — тега нет нигде. */
    private static Set<String> resolve(String kind, String name, Set<String> visiting) {
        String cacheKey = kind + " " + name;
        Set<String> cached = RESOLVED.get(cacheKey);
        if (cached != null) {
            return cached;
        }
        if (!visiting.add(cacheKey)) {
            return Set.of();
        }
        PackTag pack = PACKS.getOrDefault(kind, Map.of()).get(name);
        Set<String> out = new LinkedHashSet<>();
        boolean known = false;
        if (pack == null || !pack.replace()) {
            String vanilla = Registries.world("tag " + kind + " " + name);
            if (!vanilla.equals("!")) {
                known = true;
                if (!vanilla.isEmpty()) {
                    out.addAll(List.of(vanilla.split(" ")));
                }
            }
        }
        if (pack != null) {
            known = true;
            for (String value : pack.values()) {
                if (value.startsWith("#")) {
                    Set<String> nested = resolve(kind, value.substring(1), visiting);
                    if (nested != null) {
                        out.addAll(nested);
                    }
                } else {
                    out.add(value.contains(":") ? value : "minecraft:" + value);
                }
            }
        }
        visiting.remove(cacheKey);
        if (!known) {
            return null;
        }
        Set<String> result = Collections.unmodifiableSet(out);
        RESOLVED.put(cacheKey, result);
        return result;
    }

    /** Теги из {@code data/<ns>/tags/block|item/**.json} пака по пути (каталог или корень jar). */
    static int load(Path root) throws IOException {
        Path data = root.resolve("data");
        if (!Files.isDirectory(data)) {
            return 0;
        }
        int count = 0;
        List<Path> namespaces;
        try (Stream<Path> s = Files.list(data)) {
            namespaces = s.filter(Files::isDirectory).toList();
        }
        for (Path ns : namespaces) {
            String namespace = ns.getFileName().toString().replace("/", "");
            for (String kind : List.of("block", "item", "entity_type", "fluid", "game_event", "damage_type",
                    "enchantment", "banner_pattern")) {
                Path dir = ns.resolve("tags").resolve(kind);
                if (!Files.isDirectory(dir)) {
                    continue;
                }
                List<Path> files;
                try (Stream<Path> s = Files.walk(dir)) {
                    files = s.filter(p -> p.toString().endsWith(".json")).toList();
                }
                for (Path file : files) {
                    String rel = dir.relativize(file).toString().replace('\\', '/');
                    String name = namespace + ":" + rel.substring(0, rel.length() - ".json".length());
                    PACKS.computeIfAbsent(kind, k -> new ConcurrentHashMap<>())
                            .merge(name, parse(file), Tags::merge);
                    count++;
                }
            }
        }
        RESOLVED.clear();
        return count;
    }

    private static PackTag merge(PackTag old, PackTag next) {
        if (next.replace()) {
            return next;
        }
        List<String> values = new ArrayList<>(old.values());
        values.addAll(next.values());
        return new PackTag(old.replace(), values);
    }

    private static PackTag parse(Path file) throws IOException {
        JsonObject json;
        try (Reader r = Files.newBufferedReader(file)) {
            json = JsonParser.parseReader(r).getAsJsonObject();
        }
        boolean replace = json.has("replace") && json.get("replace").getAsBoolean();
        List<String> values = new ArrayList<>();
        if (json.has("values")) {
            for (JsonElement e : json.getAsJsonArray("values")) {
                // `{ "id": ..., "required": false }` — необязательная запись.
                values.add(e.isJsonObject() ? e.getAsJsonObject().get("id").getAsString() : e.getAsString());
            }
        }
        return new PackTag(replace, values);
    }

    /** Корень пака по URI: каталог или путь внутри jar ({@code jar:file:...!/pack}). */
    private static Path open(URI uri) throws IOException {
        if (uri.getScheme().equals("jar")) {
            try {
                FileSystems.newFileSystem(uri, Map.of());
            } catch (FileSystemAlreadyExistsException ignored) {
                // Уже открыта: Path.of(uri) найдёт её сам.
            }
        }
        return Path.of(uri);
    }

    record Pack(String name) implements DiscoveredDatapack {
        @Override public String getName() { return name; }
        @Override public Component getTitle() { return Component.text(name); }
        @Override public Component getDescription() { return Component.empty(); }
        @Override public boolean isRequired() { return false; }
        @Override public Datapack.Compatibility getCompatibility() { return Datapack.Compatibility.COMPATIBLE; }
        @Override public Set<FeatureFlag> getRequiredFeatures() { return Set.of(); }
        @Override public DatapackSource getSource() { return DatapackSource.PLUGIN; }
    }

    /** Настройки пака: сам он включается, только если плагин об этом попросил. */
    private static final class Options implements DatapackRegistrar.Configurer {
        boolean enabled;

        @Override public DatapackRegistrar.Configurer title(Component title) { return this; }
        @Override public DatapackRegistrar.Configurer autoEnableOnServerStart(boolean value) {
            enabled = value;
            return this;
        }
        @Override public DatapackRegistrar.Configurer position(boolean fixed, Datapack.Position position) {
            return this;
        }
    }

    /**
     * Паки плагинов — в каталог мира: генерацию, биомы и измерения из них
     * читает ядро, а внутрь jar ему ходить незачем.
     */
    static List<String> unpack(Path target) throws IOException {
        if (Files.isDirectory(target)) {
            try (Stream<Path> old = Files.walk(target)) {
                for (Path p : old.sorted(java.util.Comparator.reverseOrder()).toList()) {
                    Files.delete(p);
                }
            }
        }
        List<String> out = new ArrayList<>();
        for (Path root : List.copyOf(ROOTS.values())) {
            Path dir = target.resolve(String.valueOf(out.size()));
            Files.createDirectories(dir);
            try (Stream<Path> files = Files.walk(root)) {
                for (Path from : (Iterable<Path>) files::iterator) {
                    Path to = dir.resolve(root.relativize(from).toString()).normalize();
                    if (!to.startsWith(dir)) {
                        continue;
                    }
                    if (Files.isDirectory(from)) {
                        Files.createDirectories(to);
                    } else {
                        Files.copy(from, to);
                    }
                }
            }
            out.add(dir.toAbsolutePath().toString());
        }
        return out;
    }

    /** Регистратор {@code DATAPACK_DISCOVERY}: теги пака идут в API, остальное — ядру. */
    static final class Registrar implements DatapackRegistrar {
        private final String owner;

        Registrar(String owner) {
            this.owner = owner;
        }

        @Override public boolean hasPackDiscovered(String name) { return DISCOVERED.containsKey(name); }
        @Override public DiscoveredDatapack getDiscoveredPack(String name) { return DISCOVERED.get(name); }
        @Override public boolean removeDiscoveredPack(String name) {
            ROOTS.remove(name);
            return DISCOVERED.remove(name) != null;
        }
        @Override public Map<String, DiscoveredDatapack> getDiscoveredPacks() {
            return Collections.unmodifiableMap(new LinkedHashMap<>(DISCOVERED));
        }

        @Override
        public DiscoveredDatapack discoverPack(URI uri, String id, Consumer<Configurer> configurer) throws IOException {
            return discoverPack(open(uri), id, configurer);
        }

        @Override
        public DiscoveredDatapack discoverPack(Path path, String id, Consumer<Configurer> configurer)
                throws IOException {
            // Имя пака в Paper — `плагин/id`.
            String name = owner.toLowerCase(java.util.Locale.ROOT) + "/" + id;
            Options options = new Options();
            if (configurer != null) {
                configurer.accept(options);
            }
            Path root = Files.isRegularFile(path) ? FileSystems.newFileSystem(path).getPath("/") : path;
            if (options.enabled) {
                int tags = load(root);
                ROOTS.put(name, root);
                Bridge.log(3, "datapack " + name + ": " + tags + " tag file(s)");
            } else {
                Bridge.log(3, "datapack " + name + ": discovered, not enabled");
            }
            Pack pack = new Pack(name);
            DISCOVERED.put(name, pack);
            return pack;
        }

        @Override
        public DiscoveredDatapack discoverPack(PluginMeta meta, URI uri, String id, Consumer<Configurer> configurer)
                throws IOException {
            return discoverPack(uri, id, configurer);
        }

        @Override
        public DiscoveredDatapack discoverPack(PluginMeta meta, Path path, String id, Consumer<Configurer> configurer)
                throws IOException {
            return discoverPack(path, id, configurer);
        }
    }

    /** Событие {@code DATAPACK_DISCOVERY}. */
    record DiscoveryEvent(DatapackRegistrar registrar) implements ReloadableRegistrarEvent<DatapackRegistrar> {
        @Override public Cause cause() { return Cause.INITIAL; }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static ReloadableRegistrarEvent<?> event(String phase, Object registry) {
        io.papermc.paper.registry.RegistryKey key =
                (io.papermc.paper.registry.RegistryKey) registry;
        if (phase.equals("pre_flatten")) {
            return new PreEvent(new PreRegistrar(key));
        }
        return new PostEvent(new PostRegistrar(key));
    }

    static final class PostEvent<T> implements ReloadableRegistrarEvent<PostFlattenTagRegistrar<T>> {
        private final PostFlattenTagRegistrar<T> registrar;
        PostEvent(PostFlattenTagRegistrar<T> registrar) { this.registrar = registrar; }
        @Override public PostFlattenTagRegistrar<T> registrar() { return registrar; }
        @Override public Cause cause() { return Cause.INITIAL; }
    }

    static final class PreEvent<T> implements ReloadableRegistrarEvent<PreFlattenTagRegistrar<T>> {
        private final PreFlattenTagRegistrar<T> registrar;
        PreEvent(PreFlattenTagRegistrar<T> registrar) { this.registrar = registrar; }
        @Override public PreFlattenTagRegistrar<T> registrar() { return registrar; }
        @Override public Cause cause() { return Cause.INITIAL; }
    }

    private static String kind(io.papermc.paper.registry.RegistryKey<?> key) {
        return key.key().value();
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static final class PostRegistrar<T> implements PostFlattenTagRegistrar<T> {
        private final io.papermc.paper.registry.RegistryKey<T> registry;
        private final String kind;

        PostRegistrar(io.papermc.paper.registry.RegistryKey<T> registry) {
            this.registry = registry;
            this.kind = kind(registry);
        }

        private java.util.Map<String, PackTag> tags() {
            return kind == null ? Map.of() : PACKS.getOrDefault(kind, Map.of());
        }

        @Override public io.papermc.paper.registry.RegistryKey<T> registryKey() { return registry; }

        @Override public Map<io.papermc.paper.registry.tag.TagKey<T>,
                java.util.Collection<io.papermc.paper.registry.TypedKey<T>>> getAllTags() {
            Map<io.papermc.paper.registry.tag.TagKey<T>,
                    java.util.Collection<io.papermc.paper.registry.TypedKey<T>>> out =
                    new LinkedHashMap<>();
            for (String name : tags().keySet()) {
                io.papermc.paper.registry.tag.TagKey<T> tag =
                        io.papermc.paper.registry.tag.TagKey.create(registry, name);
                Set<String> ids = resolve(kind, name, new HashSet<>());
                List<io.papermc.paper.registry.TypedKey<T>> values = new ArrayList<>();
                if (ids != null) {
                    for (String id : ids) {
                        values.add(io.papermc.paper.registry.TypedKey.create(registry, id));
                    }
                }
                out.put(tag, values);
            }
            return out;
        }

        @Override public boolean hasTag(io.papermc.paper.registry.tag.TagKey<T> tag) {
            return tags().containsKey(tag.key().asString());
        }

        @Override public java.util.Collection<io.papermc.paper.registry.TypedKey<T>> getTag(
                io.papermc.paper.registry.tag.TagKey<T> tag) {
            var all = getAllTags();
            return all.getOrDefault(tag, List.of());
        }

        @Override public void addToTag(io.papermc.paper.registry.tag.TagKey<T> tag,
                java.util.Collection<io.papermc.paper.registry.TypedKey<T>> values) {
            if (kind != null) {
                merge(kind, tag.key().asString(), false, ids(values));
            }
        }

        @Override public void setTag(io.papermc.paper.registry.tag.TagKey<T> tag,
                java.util.Collection<io.papermc.paper.registry.TypedKey<T>> values) {
            if (kind != null) {
                merge(kind, tag.key().asString(), true, ids(values));
            }
        }

        private static <T> List<String> ids(
                java.util.Collection<io.papermc.paper.registry.TypedKey<T>> values) {
            List<String> out = new ArrayList<>();
            for (var value : values) {
                out.add(value.key().asString());
            }
            return out;
        }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    static final class PreRegistrar<T> implements PreFlattenTagRegistrar<T> {
        private final io.papermc.paper.registry.RegistryKey<T> registry;
        private final String kind;

        PreRegistrar(io.papermc.paper.registry.RegistryKey<T> registry) {
            this.registry = registry;
            this.kind = kind(registry);
        }

        private java.util.Map<String, PackTag> tags() {
            return kind == null ? Map.of() : PACKS.getOrDefault(kind, Map.of());
        }

        @Override public io.papermc.paper.registry.RegistryKey<T> registryKey() { return registry; }

        @Override public Map<io.papermc.paper.registry.tag.TagKey<T>,
                java.util.Collection<io.papermc.paper.tag.TagEntry<T>>> getAllTags() {
            Map<io.papermc.paper.registry.tag.TagKey<T>,
                    java.util.Collection<io.papermc.paper.tag.TagEntry<T>>> out =
                    new LinkedHashMap<>();
            for (var entry : tags().entrySet()) {
                io.papermc.paper.registry.tag.TagKey<T> tag =
                        io.papermc.paper.registry.tag.TagKey.create(registry, entry.getKey());
                List<io.papermc.paper.tag.TagEntry<T>> values = new ArrayList<>();
                for (String value : entry.getValue().values()) {
                    values.add(value.startsWith("#")
                            ? io.papermc.paper.tag.TagEntry.tagEntry(
                                    io.papermc.paper.registry.tag.TagKey.create(
                                            registry, value.substring(1)))
                            : io.papermc.paper.tag.TagEntry.valueEntry(
                                    io.papermc.paper.registry.TypedKey.create(registry, value)));
                }
                out.put(tag, values);
            }
            return out;
        }

        @Override public boolean hasTag(io.papermc.paper.registry.tag.TagKey<T> tag) {
            return tags().containsKey(tag.key().asString());
        }

        @Override public List<io.papermc.paper.tag.TagEntry<T>> getTag(
                io.papermc.paper.registry.tag.TagKey<T> tag) {
            return new ArrayList<>(getAllTags().getOrDefault(tag, List.of()));
        }

        @Override public void addToTag(io.papermc.paper.registry.tag.TagKey<T> tag,
                java.util.Collection<io.papermc.paper.tag.TagEntry<T>> values) {
            if (kind != null) {
                merge(kind, tag.key().asString(), false, entries(values));
            }
        }

        @Override public void setTag(io.papermc.paper.registry.tag.TagKey<T> tag,
                java.util.Collection<io.papermc.paper.tag.TagEntry<T>> values) {
            if (kind != null) {
                merge(kind, tag.key().asString(), true, entries(values));
            }
        }

        private static <T> List<String> entries(
                java.util.Collection<io.papermc.paper.tag.TagEntry<T>> values) {
            List<String> out = new ArrayList<>();
            for (var value : values) {
                out.add((value.isTag() ? "#" : "") + value.key().asString());
            }
            return out;
        }
    }

    private static void merge(String kind, String name, boolean replace, List<String> values) {
        PACKS.computeIfAbsent(kind, k -> new ConcurrentHashMap<>())
                .merge(name, new PackTag(replace, values), Tags::merge);
        RESOLVED.clear();
    }

    private record SimpleTag<T extends Keyed>(NamespacedKey key, Set<T> values) implements Tag<T> {
        @Override public NamespacedKey getKey() { return key; }
        @Override public boolean isTagged(T item) { return values.contains(item); }
        @Override public Set<T> getValues() { return values; }
    }
}
