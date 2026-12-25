import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeModel;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.NewObjectInstruction;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;

/**
 * Сверка моста с paper-api без запуска сервера: какие события никто не создаёт
 * и какие методы интерфейсов отвечает мягкая заглушка {@code Stub.Soft}.
 *
 * <pre>java tools/audit/ApiAudit.java dist [events|methods|all]</pre>
 */
public final class ApiAudit {
    public static void main(String[] args) throws Exception {
        Path dist = Path.of(args.length > 0 ? args[0] : "dist");
        String mode = args.length > 1 ? args[1] : "all";
        List<URL> urls = new ArrayList<>();
        Path impl = dist.resolve("chunkwake-api.jar");
        urls.add(impl.toUri().toURL());
        Path api = null;
        try (var libs = Files.list(dist.resolve("libs"))) {
            for (Path p : (Iterable<Path>) libs::iterator) {
                urls.add(p.toUri().toURL());
                if (p.getFileName().toString().startsWith("paper-api")) {
                    api = p;
                }
            }
        }
        if (api == null) {
            throw new IllegalStateException("нет paper-api в " + dist);
        }
        try (URLClassLoader loader = new URLClassLoader(urls.toArray(URL[]::new))) {
            if (!mode.equals("methods")) {
                events(api, impl, loader);
            }
            if (!mode.equals("events")) {
                methods(api, loader);
            }
        }
    }

    private static void events(Path api, Path impl, ClassLoader loader) throws Exception {
        Set<String> made = new TreeSet<>();
        try (JarFile jar = new JarFile(impl.toFile())) {
            for (Enumeration<JarEntry> it = jar.entries(); it.hasMoreElements();) {
                JarEntry e = it.nextElement();
                if (!e.getName().endsWith(".class")) {
                    continue;
                }
                try (InputStream in = jar.getInputStream(e)) {
                    ClassModel model = ClassFile.of().parse(in.readAllBytes());
                    model.methods().forEach(m -> m.code().ifPresent(code -> created(code, made)));
                }
            }
        }
        Class<?> event = loader.loadClass("org.bukkit.event.Event");
        int total = 0;
        Set<String> missing = new TreeSet<>();
        for (String name : names(api)) {
            Class<?> c = load(loader, name);
            if (c == null || !event.isAssignableFrom(c) || Modifier.isAbstract(c.getModifiers())) {
                continue;
            }
            total++;
            // Класс-предок «создан», если создан он сам: наследник стреляет в его список,
            // только если не завёл своего HandlerList.
            if (!made.contains(name)) {
                missing.add((c.isAnnotationPresent(Deprecated.class) ? "(deprecated) " : "") + name);
            }
        }
        System.out.println("== события: " + (total - missing.size()) + "/" + total);
        missing.forEach(System.out::println);
    }

    private static void created(CodeModel code, Set<String> made) {
        for (var el : code) {
            if (el instanceof NewObjectInstruction n) {
                made.add(n.className().asInternalName().replace('/', '.'));
            } else if (el instanceof InvokeInstruction) {
                // конструктор предка не считается созданием
            }
        }
    }

    private static final String B = "dev.chunkwake.bridge.";

    private static void methods(Path api, ClassLoader loader) throws Exception {
        Map<String, String> pairs = new TreeMap<>();
        pairs.put("org.bukkit.entity.Player", B + "PlayerImpl");
        pairs.put("org.bukkit.OfflinePlayer", B + "OfflinePlayerImpl");
        pairs.put("org.bukkit.Server", B + "ChunkwakeServer");
        pairs.put("org.bukkit.World", B + "WorldImpl");
        pairs.put("org.bukkit.block.Block", B + "BlockImpl");
        pairs.put("org.bukkit.Chunk", B + "ChunkImpl");
        pairs.put("org.bukkit.plugin.PluginManager", B + "PluginManagerImpl");
        pairs.put("org.bukkit.inventory.PlayerInventory", B + "InventoryImpl");
        pairs.put("org.bukkit.inventory.ItemFactory", B + "ItemFactoryImpl");
        pairs.put("org.bukkit.block.Sign", B + "SignImpl");
        pairs.put("org.bukkit.block.sign.SignSide", B + "SignImpl$SideImpl");
        pairs.put("org.bukkit.inventory.InventoryView", B + "ViewImpl");
        pairs.put("org.bukkit.inventory.ItemType", B + "Registries$ItemTypeImpl");
        pairs.put("org.bukkit.block.BlockType", B + "Registries$BlockTypeImpl");
        pairs.put("org.bukkit.damage.DamageType", B + "Registries$DamageTypeImpl");
        pairs.put("org.bukkit.entity.LightningStrike", B + "LightningStrikeImpl");
        pairs.put("org.bukkit.block.data.BlockData", B + "BlockDataImpl");
        pairs.put("org.bukkit.inventory.EntityEquipment", B + "PlayerImpl$EquipmentImpl");
        pairs.put("org.bukkit.UnsafeValues", B + "ChunkwakeServer$Unsafe");
        Class<?> living = loader.loadClass("org.bukkit.entity.LivingEntity");
        Class<?> entity = loader.loadClass("org.bukkit.entity.Entity");
        Class<?> blockData = loader.loadClass("org.bukkit.block.data.BlockData");
        Class<?> meta = loader.loadClass("org.bukkit.inventory.meta.ItemMeta");
        Class<?> state = loader.loadClass("org.bukkit.block.BlockState");
        Class<?> player = loader.loadClass("org.bukkit.entity.HumanEntity");
        for (String name : names(api)) {
            Class<?> c = load(loader, name);
            if (c == null || !c.isInterface() || pairs.containsKey(name)) {
                continue;
            }
            if (player.isAssignableFrom(c)) {
                continue;
            } else if (living.isAssignableFrom(c)) {
                pairs.put(name, B + "MobImpl");
            } else if (entity.isAssignableFrom(c)) {
                pairs.put(name, B + "NonMobImpl");
            } else if (blockData.isAssignableFrom(c)) {
                // Свойства с общими именами живут в подклассах (BlockDataTypes).
                String data = switch (c.getSimpleName()) {
                    case "Rail", "RedstoneRail" -> "BlockDataTypes$RailData";
                    case "Stairs" -> "BlockDataTypes$StairsData";
                    case "Slab" -> "BlockDataTypes$SlabData";
                    case "Chest" -> "BlockDataTypes$ChestData";
                    case "TechnicalPiston", "PistonHead" -> "BlockDataTypes$PistonData";
                    case "Comparator" -> "BlockDataTypes$ComparatorData";
                    case "StructureBlock" -> "BlockDataTypes$StructureData";
                    case "TestBlock" -> "BlockDataTypes$TestData";
                    case "TrialSpawner" -> "BlockDataTypes$TrialData";
                    case "Vault" -> "BlockDataTypes$VaultData";
                    case "RedstoneWire" -> "BlockDataTypes$WireData";
                    default -> "BlockDataImpl";
                };
                pairs.put(name, B + data);
            } else if (meta.isAssignableFrom(c)) {
                String kind = switch (c.getSimpleName()) {
                    case "ItemMeta", "BlockDataMeta", "Damageable", "Repairable" -> "ItemMetaImpl";
                    case "SkullMeta" -> "SkullMetaImpl";
                    case "ArmorMeta" -> "ItemKinds$Armor";
                    case "ColorableArmorMeta" -> "ItemKinds$ColorableArmor";
                    case "LeatherArmorMeta" -> "ItemKinds$Leather";
                    case "PotionMeta" -> "ItemKinds$Potion";
                    case "SuspiciousStewMeta" -> "ItemKinds$Stew";
                    case "FireworkMeta" -> "ItemKinds$Firework";
                    case "FireworkEffectMeta" -> "ItemKinds$Charge";
                    case "BookMeta", "WritableBookMeta" -> "ItemKinds$Book";
                    case "EnchantmentStorageMeta" -> "ItemKinds$EnchantedBook";
                    case "BannerMeta" -> "ItemKinds$Banner";
                    case "ShieldMeta" -> "ItemKinds$Shield";
                    case "BundleMeta" -> "ItemKinds$Bundle";
                    case "CrossbowMeta" -> "ItemKinds$Crossbow";
                    case "CompassMeta" -> "ItemKinds$Compass";
                    case "MapMeta" -> "ItemKinds$Map_";
                    case "SpawnEggMeta" -> "ItemKinds$SpawnEgg";
                    case "ArmorStandMeta" -> "ItemKinds$ArmorStand";
                    case "KnowledgeBookMeta" -> "ItemKinds$KnowledgeBook";
                    case "AxolotlBucketMeta" -> "ItemKinds$AxolotlBucket";
                    case "TropicalFishBucketMeta" -> "ItemKinds$TropicalFishBucket";
                    case "OminousBottleMeta" -> "ItemKinds$Ominous";
                    case "MusicInstrumentMeta" -> "ItemKinds$Horn";
                    case "BlockStateMeta" -> "ItemKinds$BlockStateKind";
                    default -> "ItemMetaImpl";
                };
                pairs.put(name, B + kind);
            } else if (state.isAssignableFrom(c)) {
                // Тот же выбор класса снимка, что и в BlockSnapshots.create.
                String impl = switch (c.getSimpleName()) {
                    case "CreatureSpawner" -> "TileStates$SpawnerState";
                    case "Banner" -> "TileStates$BannerState";
                    case "Skull" -> "TileStates$SkullState";
                    case "BrushableBlock", "SuspiciousSand", "SuspiciousGravel" -> "TileStates$BrushableState";
                    case "Campfire" -> "TileStates$CampfireState";
                    case "CommandBlock" -> "TileStates$CommandState";
                    case "Jukebox" -> "TileStates$JukeboxState";
                    case "Shelf" -> "TileStates$ShelfState";
                    case "Lectern" -> "TileStates$LecternState";
                    case "Beehive", "EntityBlockStorage" -> "TileStates$BeehiveState";
                    case "Beacon" -> "TileStates$BeaconState";
                    case "DecoratedPot" -> "TileStates$PotState";
                    case "EndGateway" -> "TileStates$GatewayState";
                    case "TrialSpawner" -> "TrialStates$SpawnerState";
                    case "Vault" -> "TrialStates$VaultState";
                    case "Sign", "HangingSign" -> "SignImpl";
                    case "Bed" -> "BlockStatesMore$BedState";
                    case "Bell" -> "BlockStatesMore$BellState";
                    case "Conduit" -> "BlockStatesMore$ConduitState";
                    case "Structure" -> "BlockStatesMore$StructureState";
                    case "SculkShrieker" -> "BlockStatesMore$ShriekerState";
                    case "SculkSensor", "CalibratedSculkSensor" -> "BlockStatesMore$SensorState";
                    case "Comparator", "CopperGolemStatue", "CreakingHeart", "DaylightDetector",
                            "EnchantingTable", "Jigsaw", "TestBlock", "TestInstanceBlock", "SculkCatalyst",
                            "TileState" -> "BlockSnapshots$Tile";
                    case "BlockState" -> "BlockSnapshots$State";
                    default -> "ContainerStateImpl";
                };
                pairs.put(name, B + impl);
            }
        }
        // Метод отчитывается там, где объявлен: LivingEntity.x не повторяется у каждого моба.
        Map<String, Set<String>> missing = new TreeMap<>();
        int total = 0;
        Set<String> seen = new TreeSet<>();
        for (var p : pairs.entrySet()) {
            Class<?> iface = load(loader, p.getKey());
            Class<?> impl = load(loader, p.getValue());
            if (iface == null || impl == null) {
                System.out.println("?? " + p);
                continue;
            }
            for (Method m : iface.getMethods()) {
                if (m.isDefault() || Modifier.isStatic(m.getModifiers())) {
                    continue;
                }
                String sig = m.getName() + params(m);
                // Общие методы снимков наследуются: считаем один раз на все классы состояний.
                boolean shared = impl.getName().contains("State") && m.getDeclaringClass().isAssignableFrom(state);
                if (!seen.add((shared ? "state" : impl.getName()) + "#" + m.getDeclaringClass().getName() + sig)) {
                    continue;
                }
                total++;
                try {
                    impl.getMethod(m.getName(), m.getParameterTypes());
                } catch (NoSuchMethodException e) {
                    if (inFacets(loader, iface, m)) {
                        continue;
                    }
                    missing.computeIfAbsent(impl.getSimpleName() + " <- " + m.getDeclaringClass().getName(),
                            k -> new TreeSet<>()).add(m.getReturnType().getSimpleName() + " " + sig
                                    + (m.isAnnotationPresent(Deprecated.class) ? " @Deprecated" : ""));
                }
            }
        }
        int lost = missing.values().stream().mapToInt(Set::size).sum();
        System.out.println("== методы: " + (total - lost) + "/" + total);
        missing.forEach((k, v) -> {
            System.out.println("-- " + k + " (" + v.size() + ")");
            v.forEach(s -> System.out.println("   " + s));
        });
    }

    /** Методы сущностей живут и в делегатах видов: цепочка та же, что у {@code Stub}. */
    private static boolean inFacets(ClassLoader loader, Class<?> iface, Method want) throws Exception {
        Class<?> entity = load(loader, "org.bukkit.entity.Entity");
        Class<?> player = load(loader, "org.bukkit.entity.Player");
        if (!entity.isAssignableFrom(iface) || player.isAssignableFrom(iface)) {
            return false;
        }
        Class<?> ctx = load(loader, B + "Facet$Ctx");
        var make = ctx.getDeclaredConstructors()[0];
        make.setAccessible(true);
        Method chain = load(loader, B + "Facet").getDeclaredMethod("chain", Class.class, ctx, Object.class);
        chain.setAccessible(true);
        for (Object link : (Object[]) chain.invoke(null, iface, make.newInstance(null, 0, null), new Object())) {
            try {
                Class<?> have = link.getClass().getMethod(want.getName(), want.getParameterTypes()).getReturnType();
                Class<?> need = want.getReturnType();
                if (need.isPrimitive() || need.isAssignableFrom(have) || have.isAssignableFrom(need)) {
                    return true;
                }
            } catch (NoSuchMethodException ignored) {
                // Следующее звено.
            }
        }
        return false;
    }

    private static String params(Method m) {
        StringBuilder sb = new StringBuilder("(");
        for (Class<?> p : m.getParameterTypes()) {
            sb.append(sb.length() > 1 ? "," : "").append(p.getSimpleName());
        }
        return sb.append(')').toString();
    }

    private static Class<?> load(ClassLoader loader, String name) {
        try {
            return Class.forName(name, false, loader);
        } catch (Throwable t) {
            return null;
        }
    }

    private static List<String> names(Path jar) throws Exception {
        List<String> out = new ArrayList<>();
        try (JarFile f = new JarFile(jar.toFile())) {
            f.stream().map(JarEntry::getName)
                    .filter(n -> n.endsWith(".class") && !n.contains("package-info") && !n.startsWith("META-INF"))
                    .forEach(n -> out.add(n.substring(0, n.length() - 6).replace('/', '.')));
        }
        return out;
    }
}
