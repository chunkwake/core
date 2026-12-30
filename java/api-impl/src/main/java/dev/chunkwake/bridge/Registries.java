package dev.chunkwake.bridge;

import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.registry.tag.Tag;
import io.papermc.paper.registry.tag.TagKey;
import java.util.Collection;
import java.util.Iterator;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Function;
import java.util.stream.Stream;
import org.bukkit.Keyed;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.damage.DamageEffect;
import org.bukkit.damage.DamageScaling;
import org.bukkit.damage.DamageType;
import org.bukkit.damage.DeathMessageType;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ItemType;

/**
 * Реестры paper-api (находится через ServiceLoader). {@code Material.asItemType},
 * {@code ItemStack.of} и {@code DamageType.*} идут сюда; предметы — из данных
 * Rust-сервера, остальные реестры пока пустые.
 */
public final class Registries implements RegistryAccess {
    /** Предметы сервера: ключ → размер стопки. Заполняется до загрузки плагинов. */
    private static final Map<NamespacedKey, Integer> ITEM_STACKS = new ConcurrentHashMap<>();

    /*
     * Реестры создаются лениво в экземпляре: первый KeyedRegistry инициализирует
     * интерфейс Registry, а его <clinit> сам вызывает getRegistry — статические
     * поля в этот момент ещё были бы null.
     */
    private KeyedRegistry<ItemType> items;
    private KeyedRegistry<org.bukkit.block.BlockType> blocks;
    private KeyedRegistry<org.bukkit.inventory.MenuType> menus;

    /** Меню 26.3 (`menu`): нужны `MenuType` и `InventoryType` при инициализации. */
    private static final List<String> MENUS = List.of("generic_9x1", "generic_9x2", "generic_9x3", "generic_9x4",
            "generic_9x5", "generic_9x6", "generic_3x3", "crafter_3x3", "anvil", "beacon", "blast_furnace",
            "brewing_stand", "crafting", "enchantment", "furnace", "grindstone", "hopper", "lectern", "loom",
            "merchant", "shulker_box", "smithing", "smoker", "cartography_table", "stonecutter");

    private synchronized KeyedRegistry<org.bukkit.inventory.MenuType> menus() {
        if (menus == null) {
            menus = new KeyedRegistry<>(
                    k -> k.getNamespace().equals("minecraft") && MENUS.contains(k.getKey())
                            ? Stub.of(org.bukkit.inventory.MenuType.Typed.class, new MenuTypeImpl(k)) : null,
                    () -> MENUS.stream().map(NamespacedKey::minecraft));
        }
        return menus;
    }

    /** {@link org.bukkit.inventory.MenuType}: ключ и создание окна ({@code Menus}). */
    static final class MenuTypeImpl {
        private final NamespacedKey key;

        MenuTypeImpl(NamespacedKey key) {
            this.key = key;
        }

        public NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        public Class<? extends org.bukkit.inventory.InventoryView> getInventoryViewClass() {
            return org.bukkit.inventory.InventoryView.class;
        }
        public org.bukkit.inventory.InventoryView create(org.bukkit.entity.HumanEntity who,
                net.kyori.adventure.text.Component title) {
            return Menus.create(key.getKey(), who, title, null, null, true);
        }
        public org.bukkit.inventory.InventoryView create(org.bukkit.entity.HumanEntity who, String title) {
            return create(who, title == null ? null
                    : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(title));
        }
        public Object builder() { return Menus.builder(key.getKey()); }
        public org.bukkit.inventory.MenuType.Typed<?, ?> typed() {
            return (org.bukkit.inventory.MenuType.Typed<?, ?>) org.bukkit.Registry.MENU.get(key);
        }
        public org.bukkit.inventory.MenuType.Typed<?, ?> typed(Class<?> view) { return typed(); }
        public boolean isEnabledByFeature(org.bukkit.World world) { return true; }

        @Override
        public String toString() {
            return key.toString();
        }
    }
    private KeyedRegistry<DamageType> damageTypes;
    private KeyedRegistry<org.bukkit.potion.PotionEffectType> effects;
    private KeyedRegistry<org.bukkit.enchantments.Enchantment> enchantments;

    /** Чары сервера (запрос {@code enchantments}): строки с уровнями, весом и ценой. */
    /** Bukkit-легаси имена зачарований (1.12-) → современные ключи. */
    private static final Map<String, String> LEGACY_ENCHANTS = Map.ofEntries(
            Map.entry("DAMAGE_ALL", "sharpness"),
            Map.entry("DAMAGE_UNDEAD", "smite"),
            Map.entry("DAMAGE_ARTHROPODS", "bane_of_arthropods"),
            Map.entry("PROTECTION_ENVIRONMENTAL", "protection"),
            Map.entry("PROTECTION_FIRE", "fire_protection"),
            Map.entry("PROTECTION_FALL", "feather_falling"),
            Map.entry("PROTECTION_EXPLOSIONS", "blast_protection"),
            Map.entry("PROTECTION_PROJECTILE", "projectile_protection"),
            Map.entry("OXYGEN", "respiration"),
            Map.entry("WATER_WORKER", "aqua_affinity"),
            Map.entry("DEPTH_STRIDER", "depth_strider"),
            Map.entry("FROST_WALKER", "frost_walker"),
            Map.entry("BINDING_CURSE", "binding_curse"),
            Map.entry("VANISHING_CURSE", "vanishing_curse"),
            Map.entry("DIG_SPEED", "efficiency"),
            Map.entry("SILK_TOUCH", "silk_touch"),
            Map.entry("DURABILITY", "unbreaking"),
            Map.entry("LOOT_BONUS_BLOCKS", "fortune"),
            Map.entry("LOOT_BONUS_MOBS", "looting"),
            Map.entry("LUCK", "luck_of_the_sea"),
            Map.entry("LURE", "lure"),
            Map.entry("MENDING", "mending"),
            Map.entry("ARROW_DAMAGE", "power"),
            Map.entry("ARROW_KNOCKBACK", "punch"),
            Map.entry("ARROW_FIRE", "flame"),
            Map.entry("ARROW_INFINITE", "infinity"),
            Map.entry("CHANNELING", "channeling"),
            Map.entry("IMPALING", "impaling"),
            Map.entry("LOYALTY", "loyalty"),
            Map.entry("RIPTIDE", "riptide"),
            Map.entry("MULTISHOT", "multishot"),
            Map.entry("QUICK_CHARGE", "quick_charge"),
            Map.entry("PIERCING", "piercing"),
            Map.entry("SOUL_SPEED", "soul_speed"),
            Map.entry("SWIFT_SNEAK", "swift_sneak"));

    /** Доступ к зачарованию по ключу (для Unsafe.get). */
    static org.bukkit.enchantments.Enchantment enchantment(NamespacedKey key) {
        io.papermc.paper.registry.RegistryAccess access =
                io.papermc.paper.registry.RegistryAccess.registryAccess();
        if (access instanceof Registries registries) {
            return registries.enchantments().get(key);
        }
        return null;
    }

    private synchronized KeyedRegistry<org.bukkit.enchantments.Enchantment> enchantments() {
        if (enchantments == null) {
            // Ответ ядра читается при первом обращении: в `bootstrap` его ещё нет,
            // а `Registry.ENCHANTMENT` держит этот объект всегда.
            RegistryValues.Lazy<Map<NamespacedKey, String[]>> all = new RegistryValues.Lazy<>(() -> {
                Map<NamespacedKey, String[]> out = new java.util.LinkedHashMap<>();
                for (String line : world("enchantments").split("\n")) {
                    String[] f = line.trim().split(" ");
                    NamespacedKey k = f.length == 10 ? NamespacedKey.fromString(f[0]) : null;
                    if (k != null) {
                        out.put(k, f);
                    }
                }
                return out;
            });
            enchantments = new KeyedRegistry<>(
                    k -> {
                        String[] f = all.get().get(legacyEnchantment(k));
                        return f == null ? null : new EnchantmentImpl(NamespacedKey.fromString(f[0]), f);
                    },
                    () -> all.get().keySet().stream());
        }
        return enchantments;
    }

    /** Legacy-имена (DAMAGE_ALL, PROTECTION_FIRE, ...) Paper находит через реестр. */
    private static NamespacedKey legacyEnchantment(NamespacedKey key) {
        if (!key.getNamespace().equals(NamespacedKey.MINECRAFT)) {
            return key;
        }
        for (Map.Entry<String, String> alias : LEGACY_ENCHANTS.entrySet()) {
            if (alias.getKey().equalsIgnoreCase(key.getKey())) {
                return NamespacedKey.minecraft(alias.getValue());
            }
        }
        return key;
    }

    /** Эффекты сервера по порядку ID (запрос {@code effects} к Rust). */
    private synchronized KeyedRegistry<org.bukkit.potion.PotionEffectType> effects() {
        if (effects == null) {
            RegistryValues.Lazy<Map<NamespacedKey, Integer>> keys = new RegistryValues.Lazy<>(() -> {
                Map<NamespacedKey, Integer> out = new java.util.LinkedHashMap<>();
                for (String line : world("effects").split("\n")) {
                    NamespacedKey k = NamespacedKey.fromString(line.trim());
                    if (k != null) {
                        out.put(k, out.size() + 1);
                    }
                }
                return out;
            });
            effects = new KeyedRegistry<>(
                    k -> keys.get().containsKey(k) ? new EffectTypeImpl(k, keys.get().get(k)) : null,
                    () -> keys.get().keySet().stream());
        }
        return effects;
    }

    private synchronized KeyedRegistry<ItemType> items() {
        if (items == null) {
            items = new KeyedRegistry<>(
                    k -> ITEM_STACKS.containsKey(k) ? Stub.of(ItemType.Typed.class, new ItemTypeImpl(k)) : null,
                    () -> ITEM_STACKS.keySet().stream());
        }
        return items;
    }

    /** Блоки из таблицы сервера: запрос по ключу, полный список кусками. */
    private synchronized KeyedRegistry<org.bukkit.block.BlockType> blocks() {
        if (blocks == null) {
            blocks = new KeyedRegistry<>(
                    k -> isBlock(k) ? Stub.of(org.bukkit.block.BlockType.Typed.class, new BlockTypeImpl(k)) : null,
                    () -> blockKeys().stream());
        }
        return blocks;
    }

    private static final Map<NamespacedKey, Boolean> IS_BLOCK = new ConcurrentHashMap<>();
    private static final Map<NamespacedKey, Boolean> IS_SOLID = new ConcurrentHashMap<>();
    private static final Map<NamespacedKey, Boolean> IS_OCCLUDING = new ConcurrentHashMap<>();
    private static volatile List<NamespacedKey> blockKeys;

    static boolean isBlock(NamespacedKey k) {
        Boolean known = IS_BLOCK.get(k);
        if (known != null) {
            return known;
        }
        String reply = world("isblock " + k);
        if (!reply.isEmpty()) {
            IS_BLOCK.put(k, "1".equals(reply));
        } else {
            // `bootstrap` плагинов: Rust ещё не готов отвечать, а блоки из
            // данных уже загружены ({@link BlockBootstrap}).
            return net.minecraft.core.registries.BuiltInRegistries.BLOCK.containsKey(
                    net.minecraft.resources.Identifier.parse(k.toString()));
        }
        return "1".equals(reply);
    }

    /** {@code Typed#isSolid}: флаг SOLID (бит 1) из реестра состояний Rust. */
    static boolean isSolid(NamespacedKey k) {
        return IS_SOLID.computeIfAbsent(k, key -> {
            try {
                int flags = Integer.parseInt(world("blockflags " + key).trim());
                return (flags & 2) != 0;
            } catch (NumberFormatException e) {
                return false;
            }
        });
    }

    /** {@code Typed#isOccluding}: полный непрозрачный куб (Rust blockflags). */
    static boolean isOccluding(NamespacedKey k) {
        return IS_OCCLUDING.computeIfAbsent(k, key -> {
            try {
                return Integer.parseInt(world("occluding " + key).trim()) != 0;
            } catch (NumberFormatException e) {
                return false;
            }
        });
    }

    private static List<NamespacedKey> blockKeys() {
        if (blockKeys == null) {
            List<NamespacedKey> out = new java.util.ArrayList<>();
            while (true) {
                String part = world("blocks " + out.size());
                if (part.isEmpty()) {
                    break;
                }
                for (String n : part.split("\n")) {
                    if (!n.isEmpty()) {
                        out.add(NamespacedKey.fromString(n));
                    }
                }
            }
            if (out.isEmpty()) {
                return List.of();
            }
            blockKeys = List.copyOf(out);
        }
        return blockKeys;
    }

    private synchronized KeyedRegistry<DamageType> damageTypes() {
        if (damageTypes == null) {
            damageTypes = new KeyedRegistry<>(k -> Stub.of(DamageType.class, new DamageTypeImpl(k)), Stream::empty);
        }
        return damageTypes;
    }

    /** Строки {@code minecraft:stone 64}. */
    static void loadItems(String list) {
        for (String line : list.split("\n")) {
            String[] f = line.trim().split(" ");
            NamespacedKey key = f.length == 2 ? NamespacedKey.fromString(f[0]) : null;
            if (key != null) {
                ITEM_STACKS.put(key, Integer.parseInt(f[1]));
            }
        }
    }

    /**
     * Предметы из поставки ядра — до того, как Rust пришлёт свой список.
     * {@code Material} запоминает ответ реестра навсегда, а плагины с
     * {@code bootstrapper} спрашивают его раньше загрузки данных.
     */
    static void loadDefaultItems() {
        ItemDefaults.keys().forEach(k -> {
            NamespacedKey key = NamespacedKey.fromString(k);
            ITEM_STACKS.putIfAbsent(key, ItemDefaults.number(k, "max_stack_size", 64));
        });
    }

    static int maxStack(Material m) {
        return ITEM_STACKS.getOrDefault(m.getKey(), 64);
    }

    /**
     * Источник данных сервера. В сервере — запрос к Rust через мост; тесты
     * подменяют его чтением тех же ванильных отчётов (без нативной части).
     */
    static volatile Function<String, String> source = Bridge::world;

    static String world(String line) {
        return source.apply(line);
    }

    /** Строки ответа {@code registry <имя> <с какой>} целиком: ответ приходит кусками. */
    static List<String> registryLines(String name) {
        List<String> out = new java.util.ArrayList<>();
        while (true) {
            String part = world("registry " + name + " " + out.size());
            if (part.isEmpty()) {
                return out;
            }
            for (String line : part.split("\n")) {
                if (!line.isEmpty()) {
                    out.add(line);
                }
            }
        }
    }

    /**
     * Порядок инициализации классов, как при загрузке Paper: {@code GameRule}
     * раньше {@code GameRules}. Иначе плагин, первым тронувший
     * {@code GameRules.X}, ловит цикл {@code <clinit>}: {@code GameRule}
     * читает ещё пустые поля {@code GameRules} и строит мост к {@code null}.
     */
    static void bootstrap() {
        try {
            Class.forName("org.bukkit.GameRule", true, Registries.class.getClassLoader());
        } catch (Throwable t) {
            Bridge.log(2, "registries: GameRule init failed: " + t);
        }
        trimLegacyMaterials();
    }

    /**
     * CraftLegacy убирает устаревшие константы из {@code Material.values()}.
     * Поля остаются для {@code valueOf}/{@code fromLegacy}, но плагины,
     * перебирающие values(), должны видеть те же 1815 современных записей, что
     * и в Paper.
     */
    private static void trimLegacyMaterials() {
        try {
            java.lang.reflect.Field values = org.bukkit.Material.class.getDeclaredField("$VALUES");
            values.setAccessible(true);
            org.bukkit.Material[] all = (org.bukkit.Material[]) values.get(null);
            org.bukkit.Material[] modern = java.util.Arrays.stream(all)
                    .filter(material -> !material.isLegacy())
                    .toArray(org.bukkit.Material[]::new);
            values.set(null, modern);
        } catch (Throwable direct) {
            // Java 17+ запрещает Field.set для статического final-массива $VALUES у enum.
            try {
                Class<?> unsafeClass = Class.forName("sun.misc.Unsafe");
                java.lang.reflect.Field theUnsafe = unsafeClass.getDeclaredField("theUnsafe");
                theUnsafe.setAccessible(true);
                Object unsafe = theUnsafe.get(null);
                java.lang.reflect.Field values = org.bukkit.Material.class.getDeclaredField("$VALUES");
                values.setAccessible(true);
                org.bukkit.Material[] all = (org.bukkit.Material[]) values.get(null);
                org.bukkit.Material[] modern = java.util.Arrays.stream(all)
                        .filter(material -> !material.isLegacy())
                        .toArray(org.bukkit.Material[]::new);
                Object base = unsafeClass.getMethod("staticFieldBase", java.lang.reflect.Field.class)
                        .invoke(unsafe, values);
                long offset = (Long) unsafeClass.getMethod("staticFieldOffset", java.lang.reflect.Field.class)
                        .invoke(unsafe, values);
                unsafeClass.getMethod("putObject", Object.class, long.class, Object.class)
                        .invoke(unsafe, base, offset, modern);
            } catch (Throwable t) {
                Bridge.log(2, "registries: Material.values trim failed: " + t);
            }
        }
    }

    /** Тип значений реестра — из объявления поля {@code RegistryKey<T>}. */
    private static final Map<RegistryKey<?>, Class<?>> TYPES = registryTypes();

    private static Map<RegistryKey<?>, Class<?>> registryTypes() {
        Map<RegistryKey<?>, Class<?>> out = new java.util.LinkedHashMap<>();
        for (java.lang.reflect.Field f : RegistryKey.class.getFields()) {
            if (f.getType() != RegistryKey.class
                    || !(f.getGenericType() instanceof java.lang.reflect.ParameterizedType p)) {
                continue;
            }
            java.lang.reflect.Type arg = p.getActualTypeArguments()[0];
            if (arg instanceof java.lang.reflect.ParameterizedType pa) {
                arg = pa.getRawType();
            }
            try {
                out.put((RegistryKey<?>) f.get(null), (Class<?>) arg);
            } catch (IllegalAccessException e) {
                throw new IllegalStateException(e);
            }
        }
        return out;
    }

    /** Все ключи реестров с типами значений (для тестов и {@code getRegistry(Class)}). */
    static Map<RegistryKey<?>, Class<?>> registryTypesView() {
        return java.util.Collections.unmodifiableMap(TYPES);
    }

    private final Map<RegistryKey<?>, KeyedRegistry<?>> generic = new ConcurrentHashMap<>();

    @Override
    @SuppressWarnings({"unchecked", "rawtypes"})
    public <T extends Keyed> Registry<T> getRegistry(Class<T> type) {
        for (var e : TYPES.entrySet()) {
            if (e.getValue() == type) {
                return getRegistry((RegistryKey) e.getKey());
            }
        }
        return new KeyedRegistry<>(k -> null, Stream::empty);
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends Keyed> Registry<T> getRegistry(RegistryKey<T> key) {
        if (key == RegistryKey.ITEM) return (Registry<T>) items().keyed(key);
        if (key == RegistryKey.BLOCK) return (Registry<T>) blocks().keyed(key);
        if (key == RegistryKey.MENU) return (Registry<T>) menus().keyed(key);
        if (key == RegistryKey.DAMAGE_TYPE) return (Registry<T>) damageTypes().keyed(key);
        if (key == RegistryKey.MOB_EFFECT) return (Registry<T>) effects().keyed(key);
        if (key == RegistryKey.ENCHANTMENT) return (Registry<T>) enchantments().keyed(key);
        KeyedRegistry<?> r = generic.get(key);
        if (r == null) {
            KeyedRegistry<?> made = RegistryValues.registry(key, TYPES.get(key));
            r = generic.putIfAbsent(key, made);
            r = r != null ? r : made;
        }
        return (Registry<T>) r.keyed(key);
    }

    /** Реестр с ленивым созданием значений по ключу. */
    static final class KeyedRegistry<T extends Keyed> implements Registry<T> {
        private final Function<NamespacedKey, T> factory;
        private final java.util.function.Supplier<Stream<NamespacedKey>> keys;
        private final Function<NamespacedKey, NamespacedKey> canonical;
        private final Map<NamespacedKey, T> cache = new ConcurrentHashMap<>();
        private volatile RegistryKey<T> registryKey;

        KeyedRegistry(Function<NamespacedKey, T> factory, java.util.function.Supplier<Stream<NamespacedKey>> keys) {
            this(factory, keys, Function.identity());
        }

        KeyedRegistry(Function<NamespacedKey, T> factory, java.util.function.Supplier<Stream<NamespacedKey>> keys,
                Function<NamespacedKey, NamespacedKey> canonical) {
            this.factory = factory;
            this.keys = keys;
            this.canonical = canonical;
        }

        @Override
        public T get(NamespacedKey key) {
            NamespacedKey lookup = key == null ? null : this.canonical.apply(key);
            if (lookup == null) {
                return null;
            }
            T v = cache.get(lookup);
            if (v == null) {
                v = factory.apply(lookup);
                if (v != null) {
                    T prev = cache.putIfAbsent(lookup, v);
                    v = prev != null ? prev : v;
                }
            }
            return v;
        }

        @Override public NamespacedKey getKey(T value) { return value.getKey(); }
        @Override public boolean hasTag(TagKey<T> key) { return Tags.has(key); }

        @Override public Tag<T> getTag(TagKey<T> key) {
            Tag<T> tag = Tags.of(key);
            if (tag == null) {
                throw new java.util.NoSuchElementException("No tag " + key);
            }
            return tag;
        }

        @Override public Collection<Tag<T>> getTags() {
            return registryKey == null ? List.of() : Tags.of(registryKey);
        }

        /** Реестр знает свой ключ: по нему ищутся теги. */
        @SuppressWarnings("unchecked")
        private Registry<T> keyed(RegistryKey<?> key) {
            registryKey = (RegistryKey<T>) key;
            return this;
        }

        @Override public Stream<T> stream() { return keys.get().map(this::get); }
        @Override public Stream<NamespacedKey> keyStream() { return keys.get(); }
        @Override public int size() { return (int) keys.get().count(); }
        @Override public Iterator<T> iterator() { return stream().iterator(); }
    }

    /** {@link ItemType}: ключ, материал, стопка, создание {@link ItemStack}. */
    static final class ItemTypeImpl {
        private final NamespacedKey key;

        ItemTypeImpl(NamespacedKey key) {
            this.key = key;
        }

        public NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        public Material asMaterial() { return Material.matchMaterial(key.toString()); }
        public boolean isSolid() { return Registries.isSolid(key); }
        public boolean isOccluding() { return Registries.isOccluding(key); }
        public int getMaxStackSize() {
            return ITEM_STACKS.getOrDefault(key, ItemDefaults.number(asMaterial(), "max_stack_size", 64));
        }
        public short getMaxDurability() { return (short) ItemDefaults.number(asMaterial(), "max_damage", 0); }
        public boolean hasBlockType() { return isBlock(key); }
        public org.bukkit.block.BlockType getBlockType() {
            return isBlock(key) ? Stub.of(org.bukkit.block.BlockType.Typed.class, new BlockTypeImpl(key)) : null;
        }
        public boolean isEdible() { return ItemDefaults.has(asMaterial(), "food"); }
        public ItemType.Typed<?> typed() {
            return Stub.of(ItemType.Typed.class, new ItemTypeImpl(key));
        }
        public ItemType.Typed<?> typed(Class<?> meta) {
            com.google.common.base.Preconditions.checkArgument(meta.isAssignableFrom(getItemMetaClass()),
                    "Cannot type item type %s to meta type %s", key, meta.getSimpleName());
            return typed();
        }
        public boolean isRecord() { return ItemDefaults.has(asMaterial(), "jukebox_playable"); }
        public boolean isFuel() { return getBurnDuration() > 0; }

        /** Тики в печи: число провайдера {@code cooking/time_*}. */
        public int getBurnDuration() {
            var fuel = ItemDefaults.of(asMaterial()).get("minecraft:cooking_fuel");
            if (fuel == null) {
                return 0;
            }
            var time = fuel.getAsJsonObject().get("burn_time");
            if (time.getAsJsonPrimitive().isNumber()) {
                return time.getAsInt();
            }
            return switch (time.getAsString().substring(time.getAsString().indexOf("time_") + 5)) {
                case "bamboo", "wool_slabs" -> 50;
                case "blaze_rod" -> 2400;
                case "boats" -> 1200;
                case "coal" -> 1600;
                case "coal_block" -> 16000;
                case "dried_kelp_block" -> 4001;
                case "dry_plants", "wood_items_extra_small", "wool" -> 100;
                case "hanging_signs" -> 800;
                case "lava_bucket" -> 20000;
                case "roots", "wood_blocks", "wood_items_small" -> 300;
                case "wood_items_large" -> 200;
                case "wood_slabs" -> 150;
                case "wool_carpets" -> 67;
                default -> 0;
            };
        }

        public boolean isCompostable() { return getCompostChance() > 0; }

        public float getCompostChance() {
            var compost = ItemDefaults.of(asMaterial()).get("minecraft:compostable");
            if (compost == null) {
                return 0f;
            }
            String layers = compost.getAsJsonObject().get("layers").getAsString();
            return switch (layers.substring(layers.lastIndexOf('/') + 1)) {
                case "low" -> 0.3f;
                case "low_medium" -> 0.5f;
                case "medium" -> 0.65f;
                case "medium_high" -> 0.85f;
                default -> 1f;
            };
        }

        /** Что остаётся в сетке крафта ({@code Item.craftingRemainder}). */
        public ItemType getCraftingRemainingItem() {
            String rest = switch (key.getKey()) {
                case "water_bucket", "lava_bucket", "milk_bucket" -> "bucket";
                case "dragon_breath", "honey_bottle" -> "glass_bottle";
                default -> null;
            };
            return rest == null ? null
                    : Stub.of(ItemType.Typed.class, new ItemTypeImpl(NamespacedKey.minecraft(rest)));
        }

        public org.bukkit.inventory.ItemRarity getItemRarity() {
            String rarity = ItemDefaults.text(asMaterial(), "rarity");
            return rarity == null ? null
                    : org.bukkit.inventory.ItemRarity.valueOf(rarity.toUpperCase(java.util.Locale.ROOT));
        }

        @SuppressWarnings("unchecked")
        public Class<? extends org.bukkit.inventory.meta.ItemMeta> getItemMetaClass() {
            ItemMetaImpl meta = ItemKinds.create(asMaterial(), new StackImpl.Data());
            if (meta == null) {
                return org.bukkit.inventory.meta.ItemMeta.class;
            }
            // Самый узкий интерфейс вида: у обычной меты это ItemMeta.
            if (meta.getClass() == ItemMetaImpl.class) {
                return org.bukkit.inventory.meta.ItemMeta.class;
            }
            for (Class<?> face : meta.getClass().getInterfaces()) {
                if (org.bukkit.inventory.meta.ItemMeta.class.isAssignableFrom(face)) {
                    return (Class<? extends org.bukkit.inventory.meta.ItemMeta>) face;
                }
            }
            return org.bukkit.inventory.meta.ItemMeta.class;
        }

        public boolean isEnabledByFeature(org.bukkit.World world) { return true; }
        public java.util.Set<io.papermc.paper.datacomponent.DataComponentType> getDefaultDataTypes() {
            return ItemData.types(ItemData.defaults(asMaterial()));
        }
        public boolean hasDefaultData(io.papermc.paper.datacomponent.DataComponentType type) {
            return ItemDefaults.of(asMaterial()).has(type.getKey().toString());
        }
        public <T> T getDefaultData(io.papermc.paper.datacomponent.DataComponentType.Valued<T> type) {
            return asMaterial() == null ? null : ItemData.get(new StackImpl(asMaterial(), 1), type);
        }
        public String getTranslationKey() {
            return (isBlock(key) ? "block." : "item.") + key.getNamespace() + "." + key.getKey();
        }
        public String translationKey() { return getTranslationKey(); }
        public ItemStack createItemStack() { return createItemStack(1); }
        public ItemStack createItemStack(int amount) { return new StackImpl(asMaterial(), amount); }

        /** Атрибуты компонента предмета по умолчанию; всегда не {@code null}. */
        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                org.bukkit.attribute.AttributeModifier> getDefaultAttributeModifiers() {
            com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                    org.bukkit.attribute.AttributeModifier> out = com.google.common.collect.LinkedHashMultimap.create();
            var list = ItemDefaults.of(asMaterial()).getAsJsonArray("minecraft:attribute_modifiers");
            if (list != null) {
                list.forEach(e -> {
                    var o = e.getAsJsonObject();
                    var attribute = org.bukkit.Registry.ATTRIBUTE.get(NamespacedKey.fromString(o.get("type").getAsString()));
                    if (attribute != null) {
                        out.put(attribute, ItemMetaImpl.modifier(new StackImpl.Data.AttrData(o.get("type").getAsString(),
                                o.get("id").getAsString(), o.get("amount").getAsDouble(),
                                o.get("operation").getAsString(), o.has("slot") ? o.get("slot").getAsString() : null)));
                    }
                });
            }
            return com.google.common.collect.ImmutableMultimap.copyOf(out);
        }

        public com.google.common.collect.Multimap<org.bukkit.attribute.Attribute,
                org.bukkit.attribute.AttributeModifier> getDefaultAttributeModifiers(
                org.bukkit.inventory.EquipmentSlot slot) {
            return com.google.common.collect.ImmutableMultimap.copyOf(com.google.common.collect.Multimaps
                    .filterValues(getDefaultAttributeModifiers(), m -> m.getSlotGroup().test(slot)));
        }

        @Override
        public String toString() {
            return key.toString();
        }
    }

    /** {@link org.bukkit.block.BlockType}: ключ, материал, предмет. */
    static final class BlockTypeImpl {
        private final NamespacedKey key;

        BlockTypeImpl(NamespacedKey key) {
            this.key = key;
        }

        public NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        public Material asMaterial() { return Material.matchMaterial(key.toString()); }
        public boolean hasItemType() { return ITEM_STACKS.containsKey(key); }
        public ItemType getItemType() {
            return hasItemType() ? Stub.of(ItemType.Typed.class, new ItemTypeImpl(key)) : null;
        }
        public boolean isAir() {
            String k = key.getKey();
            return k.equals("air") || k.equals("cave_air") || k.equals("void_air");
        }
        public boolean isBlock() { return true; }
        public org.bukkit.block.data.BlockData createBlockData() {
            return org.bukkit.Bukkit.createBlockData(asMaterial());
        }
        public org.bukkit.block.data.BlockData createBlockData(String data) {
            return org.bukkit.Bukkit.createBlockData(asMaterial(), data);
        }
        public boolean isEnabledByFeature(org.bukkit.World world) { return true; }
        public boolean isSolid() { return Registries.isSolid(key); }
        public boolean isOccluding() { return Registries.isOccluding(key); }
        private BlockInfo info() { return BlockInfo.of(key.toString()); }
        private BlockTypeTable table() { return BlockTypeTable.of(key.getKey()); }
        public boolean isFlammable() { return info().is(BlockInfo.BURNABLE); }
        public boolean isBurnable() { return table().ignite() > 0; }
        public boolean hasGravity() { return table().gravity(); }
        public boolean isInteractable() { return table().interactable(); }
        public float getHardness() { return info().hardness(); }
        public float getBlastResistance() { return info().resistance(); }
        public float getSlipperiness() { return table().friction(); }
        public boolean hasCollision() { return info().is(BlockInfo.COLLIDABLE); }
        public org.bukkit.Instrument getInstrument() { return table().instrument(); }
        public Class<? extends org.bukkit.block.data.BlockData> getBlockDataClass() {
            var def = BlockDataTable.of(key.toString());
            return def == null || def.iface == null ? org.bukkit.block.data.BlockData.class
                    : def.iface.asSubclass(org.bukkit.block.data.BlockData.class);
        }
        public java.util.Collection<org.bukkit.block.data.BlockData> createBlockDataStates() {
            var def = BlockDataTable.of(key.toString());
            if (def == null) {
                return List.of(createBlockData());
            }
            int count = 1;
            for (String[] values : def.values) {
                count *= values.length;
            }
            List<org.bukkit.block.data.BlockData> out = new java.util.ArrayList<>(count);
            for (int i = 0; i < count; i++) {
                String[] state = def.state(i);
                StringBuilder text = new StringBuilder("[");
                for (int p = 0; p < state.length; p++) {
                    text.append(p == 0 ? "" : ",").append(def.props[p]).append('=').append(state[p]);
                }
                out.add(state.length == 0 ? createBlockData() : createBlockData(text.append(']').toString()));
            }
            return List.copyOf(out);
        }
        public org.bukkit.block.BlockType.Typed<?> typed() {
            return Stub.of(org.bukkit.block.BlockType.Typed.class, new BlockTypeImpl(key));
        }
        public org.bukkit.block.BlockType.Typed<?> typed(Class<?> data) {
            com.google.common.base.Preconditions.checkArgument(data.isAssignableFrom(getBlockDataClass()),
                    "Cannot type block type %s to blockdata type %s", key, data.getSimpleName());
            return typed();
        }
        public String getTranslationKey() { return "block." + key.getNamespace() + "." + key.getKey(); }
        public String translationKey() { return getTranslationKey(); }

        @Override
        public String toString() {
            return key.toString();
        }

        @Override
        public boolean equals(Object o) {
            return o instanceof BlockTypeImpl b && b.key.equals(key);
        }

        @Override
        public int hashCode() {
            return key.hashCode();
        }
    }

    /** {@link org.bukkit.potion.PotionEffectType}: ключ, ID (с 1, как у CraftBukkit) и категория. */
    static final class EffectTypeImpl extends org.bukkit.potion.PotionEffectType {
        private static final java.util.Set<String> HARMFUL = java.util.Set.of("slowness", "mining_fatigue",
                "instant_damage", "nausea", "blindness", "hunger", "weakness", "poison", "wither", "levitation",
                "unluck", "darkness", "infested", "oozing", "weaving", "wind_charged");
        private static final java.util.Set<String> NEUTRAL = java.util.Set.of("glowing", "bad_omen", "trial_omen",
                "raid_omen");
        private final NamespacedKey key;
        private final int id;

        EffectTypeImpl(NamespacedKey key, int id) {
            this.key = key;
            this.id = id;
        }

        @Override public NamespacedKey getKey() { return key; }
        @Override public org.bukkit.potion.PotionEffect createEffect(int duration, int amplifier) {
            return new org.bukkit.potion.PotionEffect(this, isInstant() ? 1 : duration, amplifier);
        }
        @Override public boolean isInstant() {
            return switch (key.getKey()) {
                case "instant_health", "instant_damage", "saturation" -> true;
                default -> false;
            };
        }
        @Override public org.bukkit.potion.PotionEffectTypeCategory getCategory() {
            String k = key.getKey();
            return HARMFUL.contains(k) ? org.bukkit.potion.PotionEffectTypeCategory.HARMFUL
                    : NEUTRAL.contains(k) ? org.bukkit.potion.PotionEffectTypeCategory.NEUTRAL
                    : org.bukkit.potion.PotionEffectTypeCategory.BENEFICIAL;
        }
        @Override public org.bukkit.potion.PotionEffectType.Category getEffectCategory() {
            return switch (getCategory()) {
                case HARMFUL -> Category.HARMFUL;
                case NEUTRAL -> Category.NEUTRAL;
                default -> Category.BENEFICIAL;
            };
        }
        /** Цвета ванильных `MobEffect` (в `registries.json` их нет). Неизвестный ключ — белый. */
        private static final java.util.Map<String, org.bukkit.Color> COLOR = java.util.Map.ofEntries(
                java.util.Map.entry("speed", org.bukkit.Color.fromRGB(0x7CAFC6)),
                java.util.Map.entry("slowness", org.bukkit.Color.fromRGB(0x5A6C81)),
                java.util.Map.entry("haste", org.bukkit.Color.fromRGB(0xD9C043)),
                java.util.Map.entry("mining_fatigue", org.bukkit.Color.fromRGB(0x4A4217)),
                java.util.Map.entry("strength", org.bukkit.Color.fromRGB(0x932423)),
                java.util.Map.entry("instant_health", org.bukkit.Color.fromRGB(0xF82423)),
                java.util.Map.entry("instant_damage", org.bukkit.Color.fromRGB(0x430A09)),
                java.util.Map.entry("jump_boost", org.bukkit.Color.fromRGB(0x22FF4C)),
                java.util.Map.entry("nausea", org.bukkit.Color.fromRGB(0x551D4A)),
                java.util.Map.entry("regeneration", org.bukkit.Color.fromRGB(0xCD5CAB)),
                java.util.Map.entry("resistance", org.bukkit.Color.fromRGB(0x99453A)),
                java.util.Map.entry("fire_resistance", org.bukkit.Color.fromRGB(0xE49A1A)),
                java.util.Map.entry("water_breathing", org.bukkit.Color.fromRGB(0x2E5399)),
                java.util.Map.entry("invisibility", org.bukkit.Color.fromRGB(0x7F8392)),
                java.util.Map.entry("blindness", org.bukkit.Color.fromRGB(0x1F1F1F)),
                java.util.Map.entry("night_vision", org.bukkit.Color.fromRGB(0x1F1FA1)),
                java.util.Map.entry("hunger", org.bukkit.Color.fromRGB(0x587653)),
                java.util.Map.entry("weakness", org.bukkit.Color.fromRGB(0x484D48)),
                java.util.Map.entry("poison", org.bukkit.Color.fromRGB(0x4E9331)),
                java.util.Map.entry("wither", org.bukkit.Color.fromRGB(0x352A27)),
                java.util.Map.entry("health_boost", org.bukkit.Color.fromRGB(0xF87D23)),
                java.util.Map.entry("absorption", org.bukkit.Color.fromRGB(0x2552A5)),
                java.util.Map.entry("saturation", org.bukkit.Color.fromRGB(0xF82423)),
                java.util.Map.entry("glowing", org.bukkit.Color.fromRGB(0x94A061)),
                java.util.Map.entry("levitation", org.bukkit.Color.fromRGB(0xCEFFFF)),
                java.util.Map.entry("luck", org.bukkit.Color.fromRGB(0x339900)),
                java.util.Map.entry("unluck", org.bukkit.Color.fromRGB(0xC0A44D)),
                java.util.Map.entry("slow_falling", org.bukkit.Color.fromRGB(0xFFEFD1)),
                java.util.Map.entry("conduit_power", org.bukkit.Color.fromRGB(0x1DC2D1)),
                java.util.Map.entry("dolphins_grace", org.bukkit.Color.fromRGB(0x88A3BE)),
                java.util.Map.entry("bad_omen", org.bukkit.Color.fromRGB(0x0B6138)),
                java.util.Map.entry("hero_of_the_village", org.bukkit.Color.fromRGB(0x44FF44)),
                java.util.Map.entry("darkness", org.bukkit.Color.fromRGB(0x292721)));

        @Override public org.bukkit.Color getColor() {
            return COLOR.getOrDefault(key.getKey(), org.bukkit.Color.WHITE);
        }
        @Override public double getDurationModifier() { return 1.0; }
        @Override public int getId() { return id; }
        @Override public String getName() { return key.getKey().toUpperCase(Locale.ROOT); }
        @Override public Map<org.bukkit.attribute.Attribute, org.bukkit.attribute.AttributeModifier> getEffectAttributes() {
            return Map.of();
        }
        @Override public double getAttributeModifierAmount(org.bukkit.attribute.Attribute attribute, int amplifier) {
            throw new IllegalArgumentException("chunkwake: no attribute modifiers for " + key);
        }
        @Override public String getTranslationKey() { return "effect." + key.getNamespace() + "." + key.getKey(); }
        @Override public String translationKey() { return getTranslationKey(); }

        @Override
        public String toString() {
            return key.toString();
        }
    }

    /**
     * {@link org.bukkit.enchantments.Enchantment} по данным {@code data/minecraft/enchantment}:
     * {@code имя макс вес наковальня мин_база мин_шаг макс_база макс_шаг сокровище проклятие}.
     * Предметы ({@code supported_items}) и несовместимые чары ({@code exclusive_set}) —
     * запросом {@code enchantinfo} при первой проверке.
     */
    static final class EnchantmentImpl extends org.bukkit.enchantments.Enchantment {
        private final NamespacedKey key;
        private final int max, weight, anvil, minBase, minStep, maxBase, maxStep;
        private final boolean treasure, curse;

        EnchantmentImpl(NamespacedKey key, String[] f) {
            this.key = key;
            max = Integer.parseInt(f[1]);
            weight = Integer.parseInt(f[2]);
            anvil = Integer.parseInt(f[3]);
            minBase = Integer.parseInt(f[4]);
            minStep = Integer.parseInt(f[5]);
            maxBase = Integer.parseInt(f[6]);
            maxStep = Integer.parseInt(f[7]);
            treasure = f[8].equals("1");
            curse = f[9].equals("1");
        }

        @Override public NamespacedKey getKey() { return key; }
        @Override public String getName() { return key.getKey().toUpperCase(Locale.ROOT); }
        @Override public int getMaxLevel() { return max; }
        @Override public int getStartLevel() { return 1; }
        @Override public org.bukkit.enchantments.EnchantmentTarget getItemTarget() {
            return org.bukkit.enchantments.EnchantmentTarget.BREAKABLE;
        }
        @Override public boolean isTreasure() { return treasure; }
        @Override public boolean isCursed() { return curse; }

        private java.util.Set<String> supported, exclusive;

        private synchronized void info() {
            if (supported == null) {
                String[] l = world("enchantinfo " + key).split("\n", -1);
                supported = words(l.length > 0 ? l[0] : "");
                exclusive = words(l.length > 1 ? l[1] : "");
            }
        }

        private static java.util.Set<String> words(String s) {
            return s.isBlank() ? java.util.Set.of() : java.util.Set.of(s.trim().split(" "));
        }

        /** {@code Enchantment.areCompatible}: та же или из {@code exclusive_set} одной из двух. */
        @Override public boolean conflictsWith(org.bukkit.enchantments.Enchantment other) {
            if (other == null) {
                return false;
            }
            if (other.getKey().equals(key)) {
                return true;
            }
            info();
            if (exclusive.contains(other.getKey().toString())) {
                return true;
            }
            return other instanceof EnchantmentImpl o && (o.info0().contains(key.toString()));
        }

        private java.util.Set<String> info0() {
            info();
            return exclusive;
        }

        /** {@code Enchantment.canEnchant}: предмет из {@code supported_items} (книга — всегда). */
        @Override public boolean canEnchantItem(ItemStack item) {
            if (item == null || item.isEmpty()) {
                return false;
            }
            if (item.getType() == org.bukkit.Material.BOOK || item.getType() == org.bukkit.Material.ENCHANTED_BOOK) {
                return true;
            }
            info();
            return supported.contains(item.getType().getKey().toString());
        }
        /** Как {@code Enchantment.getFullname}: проклятия красные, уровень римскими при макс > 1. */
        @Override public net.kyori.adventure.text.Component displayName(int level) {
            net.kyori.adventure.text.Component c = description().color(curse
                    ? net.kyori.adventure.text.format.NamedTextColor.RED
                    : net.kyori.adventure.text.format.NamedTextColor.GRAY);
            if (level != 1 || max != 1) {
                c = c.append(net.kyori.adventure.text.Component.space())
                        .append(net.kyori.adventure.text.Component.translatable("enchantment.level." + level));
            }
            return c;
        }
        @Override public boolean isTradeable() { return !curse; }
        @Override public boolean isDiscoverable() { return !treasure; }
        @Override public int getMinModifiedCost(int level) { return minBase + minStep * (level - 1); }
        @Override public int getMaxModifiedCost(int level) { return maxBase + maxStep * (level - 1); }
        @Override public int getAnvilCost() { return anvil; }
        @SuppressWarnings("removal")
        @Override public io.papermc.paper.enchantments.EnchantmentRarity getRarity() {
            return weight >= 10 ? io.papermc.paper.enchantments.EnchantmentRarity.COMMON
                    : weight >= 5 ? io.papermc.paper.enchantments.EnchantmentRarity.UNCOMMON
                    : weight >= 2 ? io.papermc.paper.enchantments.EnchantmentRarity.RARE
                    : io.papermc.paper.enchantments.EnchantmentRarity.VERY_RARE;
        }
        @Override public float getDamageIncrease(int level, org.bukkit.entity.EntityCategory c) { return 0; }
        @Override public float getDamageIncrease(int level, org.bukkit.entity.EntityType t) { return 0; }
        @Override public java.util.Set<org.bukkit.inventory.EquipmentSlotGroup> getActiveSlotGroups() {
            return java.util.Set.of();
        }
        @Override public net.kyori.adventure.text.Component description() {
            return net.kyori.adventure.text.Component.translatable(translationKey());
        }
        @Override public io.papermc.paper.registry.set.RegistryKeySet<ItemType> getSupportedItems() {
            return io.papermc.paper.registry.set.RegistrySet.keySet(RegistryKey.ITEM);
        }
        @Override public io.papermc.paper.registry.set.RegistryKeySet<ItemType> getPrimaryItems() {
            return null;
        }
        @Override public int getWeight() { return weight; }
        @Override public io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.enchantments.Enchantment> getExclusiveWith() {
            return io.papermc.paper.registry.set.RegistrySet.keySet(RegistryKey.ENCHANTMENT);
        }
        @Override public String translationKey() { return "enchantment." + key.getNamespace() + "." + key.getKey(); }
        @Override public String getTranslationKey() { return translationKey(); }

        @Override
        public String toString() {
            String name = key.getKey();
            String display = name.isEmpty() ? name
                    : Character.toUpperCase(name.charAt(0)) + name.substring(1);
            return "CraftEnchantment{holder=Reference{ResourceKey[minecraft:enchantment / "
                    + key + "]=Enchantment " + display + "}}";
        }
    }

    /** {@link DamageType}: ключ и ванильные свойства по умолчанию. */
    static final class DamageTypeImpl {
        private final NamespacedKey key;

        DamageTypeImpl(NamespacedKey key) {
            this.key = key;
        }

        public NamespacedKey getKey() { return key; }
        public net.kyori.adventure.key.Key key() { return key; }
        public String getTranslationKey() {
            return switch (key.getKey()) {
                case "out_of_world" -> "outOfWorld";
                default -> key.getKey().toLowerCase(Locale.ROOT);
            };
        }
        public DamageScaling getDamageScaling() { return DamageScaling.WHEN_CAUSED_BY_LIVING_NON_PLAYER; }
        public DamageEffect getDamageEffect() { return null; }
        public DeathMessageType getDeathMessageType() {
            return key.getKey().equals("fall") ? DeathMessageType.FALL_VARIANTS : DeathMessageType.DEFAULT;
        }
        public float getExhaustion() {
            return switch (key.getKey()) {
                case "fall", "out_of_world", "starve", "generic" -> 0.0f;
                default -> 0.1f;
            };
        }

        @Override
        public String toString() {
            return key.toString();
        }
    }
}
