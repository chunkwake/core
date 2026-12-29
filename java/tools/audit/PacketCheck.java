import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.DataInputStream;
import java.io.BufferedInputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.RegistrySynchronization;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.common.ClientboundUpdateTagsPacket;
import net.minecraft.network.protocol.configuration.ClientboundRegistryDataPacket;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagNetworkSerialization.NetworkPayload;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;

/**
 * Разбирает пакеты нашего сервера настоящими классами игры — так же, как их
 * разобрал бы клиент: реестры и теги фазы configuration собираются через
 * {@code RegistryDataLoader} с компонентами предметов (на этом шаге клиент
 * отключается, если реестра не хватает), затем каждый пакет фазы play проходит
 * ванильный кодек и должен быть прочитан до последнего байта.
 *
 * <pre>
 * CW_DUMP=dump.bin &lt;любая проба crates/bots&gt;
 * python scripts/packet_check.py dump.bin…
 * </pre>
 */
public class PacketCheck {
    /** Сколько байт вокруг места ошибки показать ({@code -Dhex=…}). */
    private static final int HEX = Integer.getInteger("hex", 96);

    /** Что встретилось во всех записях: виды пакетов, частиц и полей сущностей. */
    private static final java.util.TreeSet<String> COVERED = new java.util.TreeSet<>();

    public static void main(String[] args) throws Exception {
        var out = System.out;
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        for (var field : net.minecraft.network.syncher.EntityDataSerializers.class.getFields()) {
            FIELDS.put(field.get(null), field.getName().toLowerCase(java.util.Locale.ROOT));
        }
        int bad = 0;
        for (String file : args) {
            bad += check(Path.of(file), out);
        }
        if (Boolean.getBoolean("coverage")) {
            coverage(out);
        }
        out.println(bad == 0 ? "packet check: ok" : "packet check: ошибок " + bad);
        out.flush();
        Runtime.getRuntime().halt(bad == 0 ? 0 : 1);
    }

    /** Чего в записях не было; {@code -Dsent=…} — пакеты, которые наш сервер умеет слать. */
    private static void coverage(java.io.PrintStream out) {
        var packets = new java.util.TreeSet<String>();
        GameProtocols.CLIENTBOUND_TEMPLATE.details().listPackets((type, id) -> packets.add(type.id().getPath()));
        var sent = new java.util.TreeSet<>(List.of(System.getProperty("sent", "").split(",")));
        sent.retainAll(packets);
        report(out, "пакеты, которые шлёт сервер", "play/", sent);
        packets.removeAll(sent);
        packets.removeIf(name -> COVERED.contains("play/" + name));
        out.println("сервер не шлёт никогда: " + String.join(" ", packets));
        var particles = new java.util.TreeSet<String>();
        BuiltInRegistries.PARTICLE_TYPE.keySet().forEach(id -> {
            // Без параметров в кодеке ошибиться не в чем.
            if (!(BuiltInRegistries.PARTICLE_TYPE.getValue(id) instanceof net.minecraft.core.particles.SimpleParticleType)) {
                particles.add(id.getPath());
            }
        });
        report(out, "частицы с параметрами", "particle/", particles);
        var fields = new java.util.TreeSet<String>();
        for (var field : net.minecraft.network.syncher.EntityDataSerializers.class.getFields()) {
            fields.add(field.getName().toLowerCase(java.util.Locale.ROOT));
        }
        report(out, "типы полей сущностей", "field/", fields);
        var components = new java.util.TreeSet<String>();
        BuiltInRegistries.DATA_COMPONENT_TYPE.forEach(type -> {
            if (!type.isTransient()) {
                components.add(BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(type).getPath());
            }
        });
        report(out, "компоненты предметов", "component/", components);
    }

    private static void report(java.io.PrintStream out, String what, String prefix, java.util.TreeSet<String> all) {
        int before = all.size();
        all.removeIf(name -> COVERED.contains(prefix + name));
        out.println(what + ": проверено " + (before - all.size()) + " из " + before
                + (all.isEmpty() ? "" : ", нет: " + String.join(" ", all)));
    }

    private static void particle(net.minecraft.core.particles.ParticleOptions options) {
        COVERED.add("particle/" + BuiltInRegistries.PARTICLE_TYPE.getKey(options.getType()).getPath());
    }

    private static final Map<Object, String> FIELDS = new java.util.IdentityHashMap<>();

    /** Обходит пакет: записи и коллекции — ради предметов в любой глубине. */
    private static void note(Object value, int depth) {
        if (value == null || depth > 8) {
            return;
        }
        if (value instanceof net.minecraft.world.item.ItemStack stack) {
            stack.getComponentsPatch().split().added().forEach(e -> COVERED.add(
                    "component/" + BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(e.type()).getPath()));
        } else if (value instanceof net.minecraft.core.particles.ParticleOptions options) {
            particle(options);
        } else if (value instanceof net.minecraft.network.syncher.SynchedEntityData.DataValue<?> field) {
            COVERED.add("field/" + FIELDS.get(field.serializer()));
            note(field.value(), depth + 1);
        } else if (value instanceof java.util.Optional<?> some) {
            some.ifPresent(v -> note(v, depth + 1));
        } else if (value instanceof java.util.Collection<?> list) {
            list.forEach(v -> note(v, depth + 1));
        } else if (value instanceof com.mojang.datafixers.util.Pair<?, ?> pair) {
            note(pair.getFirst(), depth + 1);
            note(pair.getSecond(), depth + 1);
        } else if (value instanceof net.minecraft.world.item.trading.MerchantOffer offer) {
            note(offer.getBaseCostA(), depth + 1);
            note(offer.getCostB(), depth + 1);
            note(offer.getResult(), depth + 1);
        } else if (value.getClass().getName().startsWith("net.minecraft.network.protocol.")) {
            for (var field : value.getClass().getDeclaredFields()) {
                if (!java.lang.reflect.Modifier.isStatic(field.getModifiers()) && !field.getType().isPrimitive()) {
                    try {
                        field.setAccessible(true);
                        note(field.get(value), depth + 1);
                    } catch (ReflectiveOperationException e) {
                        throw new IllegalStateException(e);
                    }
                }
            }
        }
    }

    /** Чанки, время, движение и служебное: в сверке двух серверов это шум. */
    private static final java.util.Set<String> NOISE = java.util.Set.of(
            "level_chunk_with_light", "forget_level_chunk", "chunk_batch_start", "chunk_batch_finished",
            "set_chunk_cache_center", "light_update", "keep_alive", "ping", "set_time", "bundle_delimiter",
            "move_entity_pos", "move_entity_pos_rot", "move_entity_rot", "entity_position_sync", "teleport_entity",
            "rotate_head", "set_entity_motion", "commands", "player_info_update", "update_recipes");

    /** Вид сущности по номеру — вместо случайного номера в выводе. */
    private static final Map<Integer, String> KINDS = new HashMap<>();
    private static com.mojang.serialization.DynamicOps<net.minecraft.nbt.Tag> ops;

    private static String kind(int id) {
        return KINDS.getOrDefault(id, id <= 0 ? String.valueOf(id) : "entity?");
    }

    /** Поля с номерами сущностей в пакетах. */
    private static boolean entityField(String packet, String field) {
        return field.toLowerCase(java.util.Locale.ROOT).contains("entity")
                || packet.contains("Entity") && field.equals("id")
                || java.util.Set.of("ClientboundAnimatePacket", "ClientboundSwingAnimationPacket",
                        "ClientboundUpdateAttributesPacket", "ClientboundSetEquipmentPacket",
                        "ClientboundSetPassengersPacket", "ClientboundSoundEntityPacket",
                        "ClientboundDamageEventPacket", "ClientboundHurtAnimationPacket",
                        "ClientboundUpdateMobEffectPacket", "ClientboundRemoveMobEffectPacket",
                        "ClientboundPlayerCombatKillPacket").contains(packet)
                        && java.util.Set.of("id", "playerId", "vehicle", "sourceId").contains(field);
    }

    private static <T> String encoded(com.mojang.serialization.Codec<T> codec, T value) {
        return codec.encodeStart(ops, value).mapOrElse(String::valueOf, e -> value + "!");
    }

    private static <T> String component(net.minecraft.core.component.TypedDataComponent<T> c) {
        String name = BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(c.type()).getPath();
        return name + "=" + (c.type().isTransient() ? describe(c.value(), 0) : encoded(c.type().codecOrThrow(), c.value()));
    }

    private static String joined(java.util.stream.Stream<String> parts, String open, String close, boolean sort) {
        return (sort ? parts.sorted() : parts).collect(java.util.stream.Collectors.joining(", ", open, close));
    }

    /** Содержимое пакета словами, одинаково для одинаковых пакетов двух серверов. */
    private static String describe(Object v, int depth) {
        return switch (v) {
            case null -> "null";
            case Float f -> number(f);
            case Double d -> number(d);
            case Number n -> n.toString();
            case java.util.UUID u -> "uuid";
            case net.minecraft.world.item.ItemStack s -> s.isEmpty() ? "пусто" : s.getCount() + "×" + s.getItem()
                    + joined(s.getComponentsPatch().split().added().stream().map(c -> component(c)), "[", "]", true)
                    + joined(s.getComponentsPatch().split().removed().stream().map(String::valueOf), "-[", "]", true);
            case net.minecraft.network.chat.Component c ->
                encoded(net.minecraft.network.chat.ComponentSerialization.CODEC, c);
            case net.minecraft.core.particles.ParticleOptions p ->
                encoded(net.minecraft.core.particles.ParticleTypes.CODEC, p);
            case net.minecraft.nbt.Tag t -> t.toString();
            case net.minecraft.core.Holder<?> h -> h.unwrapKey().map(k -> k.identifier().toString())
                    .orElseGet(() -> describe(h.value(), depth + 1));
            case java.util.Optional<?> o -> o.map(x -> describe(x, depth + 1)).orElse("-");
            case java.util.Map<?, ?> m -> joined(m.entrySet().stream()
                    .map(e -> describe(e.getKey(), depth + 1) + ":" + describe(e.getValue(), depth + 1)), "{", "}", true);
            case java.util.Collection<?> l -> joined(l.stream().map(x -> describe(x, depth + 1)), "[", "]",
                    l instanceof java.util.Set);
            case com.mojang.datafixers.util.Pair<?, ?> p ->
                describe(p.getFirst(), depth + 1) + "=" + describe(p.getSecond(), depth + 1);
            case int[] a -> java.util.Arrays.toString(a);
            case byte[] a -> java.util.HexFormat.of().formatHex(a);
            // Клетки `section_blocks_update` внутри секции.
            case short[] a -> joined(java.util.stream.IntStream.range(0, a.length).mapToObj(i ->
                    (a[i] >> 8 & 15) + "/" + (a[i] & 15) + "/" + (a[i] >> 4 & 15)), "[", "]", false);
            case Object[] a -> describe(java.util.Arrays.asList(a), depth + 1);
            case net.minecraft.network.syncher.SynchedEntityData.DataValue<?> f ->
                "#" + f.id() + " " + FIELDS.get(f.serializer()) + "=" + describe(f.value(), depth + 1);
            case Enum<?> e -> e.name();
            default -> {
                var type = v.getClass();
                boolean ours = type.getName().startsWith("net.minecraft.network.protocol.");
                if (depth > 12 || !ours && !type.isRecord()) {
                    String text = v.toString().replaceAll("@[0-9a-f]{5,}", "");
                    yield text;
                }
                var fields = java.util.Arrays.stream(type.getDeclaredFields())
                        .filter(f -> !java.lang.reflect.Modifier.isStatic(f.getModifiers()))
                        // Зерно звука и номер ответа случайны.
                        .filter(f -> !java.util.Set.of("seed", "stateId").contains(f.getName()));
                yield type.getSimpleName() + joined(fields.map(f -> {
                    try {
                        f.setAccessible(true);
                        Object x = f.get(v);
                        boolean entity = x instanceof Integer && ours && entityField(type.getSimpleName(), f.getName());
                        return f.getName() + "=" + (entity ? kind((Integer) x) : describe(x, depth + 1));
                    } catch (ReflectiveOperationException | RuntimeException e) {
                        return f.getName() + "=" + v;
                    }
                }), "(", ")", false);
            }
        };
    }

    /** Поля данных каждого вида: номер → сериализатор, из статики его класса и предков. */
    private static final Map<String, Map<Integer, Object>> DATA = new HashMap<>();

    private static Map<Integer, Object> dataOf(String kind) {
        return DATA.computeIfAbsent(kind.equals("я") ? "player" : kind, name -> {
            var out = new HashMap<Integer, Object>();
            try {
                for (var f : net.minecraft.world.entity.EntityTypes.class.getDeclaredFields()) {
                    if (f.getType() != net.minecraft.world.entity.EntityType.class
                            || !java.lang.reflect.Modifier.isStatic(f.getModifiers())) {
                        continue;
                    }
                    f.setAccessible(true);
                    var type = (net.minecraft.world.entity.EntityType<?>) f.get(null);
                    if (!BuiltInRegistries.ENTITY_TYPE.getKey(type).getPath().equals(name)) {
                        continue;
                    }
                    var arg = ((java.lang.reflect.ParameterizedType) f.getGenericType()).getActualTypeArguments()[0];
                    for (Class<?> c = (Class<?>) arg; c != null; c = c.getSuperclass()) {
                        for (var d : c.getDeclaredFields()) {
                            if (d.getType() == net.minecraft.network.syncher.EntityDataAccessor.class
                                    && java.lang.reflect.Modifier.isStatic(d.getModifiers())) {
                                d.setAccessible(true);
                                var a = (net.minecraft.network.syncher.EntityDataAccessor<?>) d.get(null);
                                out.put(a.id(), a.serializer());
                            }
                        }
                    }
                }
            } catch (ReflectiveOperationException e) {
                throw new IllegalStateException(e);
            }
            return out;
        });
    }

    /** Поле не того типа клиент принимает молча, а падает уже при чтении — ловим здесь. */
    private static void checkData(net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket p) {
        String kind = KINDS.get(p.id());
        var known = kind == null ? Map.<Integer, Object>of() : dataOf(kind);
        if (known.isEmpty()) {
            return;
        }
        for (var v : p.packedItems()) {
            if (known.get(v.id()) != v.serializer()) {
                throw new IllegalStateException(kind + ": поле " + v.id() + " типа " + FIELDS.get(v.serializer())
                        + ", а нужно " + FIELDS.getOrDefault(known.get(v.id()), "—"));
            }
        }
    }

    private static String number(double v) {
        return new java.math.BigDecimal(Double.isFinite(v) ? v : 0).setScale(3, java.math.RoundingMode.HALF_UP)
                .stripTrailingZeros().toPlainString();
    }

    private static int check(Path file, java.io.PrintStream out) throws Exception {
        var elements = new HashMap<ResourceKey<? extends Registry<?>>, List<RegistrySynchronization.PackedRegistryEntry>>();
        var tags = new HashMap<ResourceKey<? extends Registry<?>>, NetworkPayload>();
        var seen = new TreeMap<String, Integer>();
        var errors = new TreeMap<String, Integer>();
        RegistryAccess.Frozen access = null;
        net.minecraft.network.ProtocolInfo<?> play = null;
        PalettedContainerFactory sections = null;
        int total = 0;
        String target = file.toString().replaceFirst("\\.bin$", ".trace");
        KINDS.clear();
        try (var trace = Boolean.getBoolean("trace") ? new java.io.PrintStream(target, "UTF-8") : null;
                var in = new DataInputStream(new BufferedInputStream(Files.newInputStream(file)))) {
            while (in.available() > 0) {
                int phase = in.readUnsignedByte();
                byte[] body = new byte[in.readInt()];
                if (in.readNBytes(body, 0, body.length) < body.length) {
                    break; // проба оборвалась посреди записи
                }
                total++;
                ByteBuf buf = Unpooled.wrappedBuffer(body);
                if (phase == 1 && play == null) {
                    try {
                        access = registries(elements, tags);
                    } catch (Throwable e) {
                        out.println(file + ": реестры: " + root(e));
                        return 1;
                    }
                    play = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(access));
                    sections = PalettedContainerFactory.create(access);
                    ops = access.createSerializationContext(net.minecraft.nbt.NbtOps.INSTANCE);
                }
                int id = net.minecraft.network.VarInt.read(buf.duplicate());
                String name = (phase == 0 ? "configuration" : "play") + " " + id;
                try {
                    var info = phase == 0 ? ConfigurationProtocols.CLIENTBOUND : play;
                    Packet<?> packet = (Packet<?>) info.codec().decode(buf);
                    name = (phase == 0 ? "configuration/" : "play/") + packet.type().id().getPath();
                    if (buf.isReadable()) {
                        throw new IllegalStateException("лишние байты: " + buf.readableBytes());
                    }
                    if (phase == 1) {
                        note(packet, 0);
                        if (packet instanceof net.minecraft.network.protocol.game.ClientboundLoginPacket p) {
                            KINDS.put(p.playerId(), "я");
                        } else if (packet instanceof net.minecraft.network.protocol.game.ClientboundAddEntityPacket p) {
                            KINDS.put(p.getId(), BuiltInRegistries.ENTITY_TYPE.getKey(p.getType()).getPath());
                        }
                        if (packet instanceof net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket p) {
                            checkData(p);
                        }
                        String kind = packet.type().id().getPath();
                        if (trace != null && !NOISE.contains(kind)) {
                            trace.println(kind + " " + describe(packet, 0).replace('\n', ' '));
                        }
                    }
                    if (packet instanceof ClientboundRegistryDataPacket p) {
                        elements.computeIfAbsent(p.registry(), k -> new ArrayList<>()).addAll(p.entries());
                    } else if (packet instanceof ClientboundUpdateTagsPacket p) {
                        tags.putAll(p.tags());
                    } else if (packet instanceof ClientboundLevelChunkWithLightPacket p) {
                        FriendlyByteBuf data = p.chunkData().getReadBuffer();
                        while (data.isReadable()) {
                            new LevelChunkSection(sections).read(data);
                        }
                    }
                } catch (Throwable e) {
                    int at = Math.max(0, Math.min(buf.readerIndex(), body.length) - HEX / 2);
                    String bytes = "прочитано " + buf.readerIndex() + " из " + body.length + ", байты с " + at + ": "
                            + java.util.HexFormat.of().formatHex(body, at, Math.min(body.length, at + HEX));
                    errors.merge(name + ": " + root(e) + "\n      " + bytes, 1, Integer::sum);
                }
                seen.merge(name, 1, Integer::sum);
                COVERED.add(name);
            }
        }
        out.println(file + ": пакетов " + total + ", видов " + seen.size() + ", ошибок " + errors.size());
        errors.forEach((e, n) -> out.println("  " + n + "× " + e));
        if (System.getenv("LIST") != null) {
            seen.forEach((k, n) -> out.println("    " + k + " " + n));
        }
        if (play == null) {
            out.println("  до фазы play не дошло");
            return errors.size() + 1;
        }
        return errors.size();
    }

    /** {@code RegistryDataCollector.collectGameRegistries} клиента. */
    private static RegistryAccess.Frozen registries(
            Map<ResourceKey<? extends Registry<?>>, List<RegistrySynchronization.PackedRegistryEntry>> elements,
            Map<ResourceKey<? extends Registry<?>>, NetworkPayload> tags) {
        var layers = RegistryLayer.createRegistryAccess();
        RegistryAccess.Frozen builtin = layers.getLayer(RegistryLayer.STATIC);
        builtin.registries().forEach(entry -> bind(entry.value(), tags.get(entry.key())));
        var data = new HashMap<ResourceKey<? extends Registry<?>>, RegistryDataLoader.NetworkedRegistryData>();
        elements.forEach((key, list) -> data.put(key, new RegistryDataLoader.NetworkedRegistryData(
                list, tags.getOrDefault(key, NetworkPayload.EMPTY))));
        var pack = new MultiPackResourceManager(PackType.SERVER_DATA,
                List.of(ServerPacksSource.createVanillaPackSource().fullResources()));
        List<HolderLookup.RegistryLookup<?>> lookups = new ArrayList<>();
        builtin.registries().forEach(entry -> lookups.add(entry.value()));
        var loaded = RegistryDataLoader.load(data, pack, lookups, RegistryDataLoader.SYNCHRONIZED_REGISTRIES, Runnable::run).join();
        var access = layers.replaceFrom(RegistryLayer.WORLD, loaded).compositeAccess();
        BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(access).forEach(pending -> pending.apply());
        return access;
    }

    private static <T> void bind(Registry<T> registry, NetworkPayload payload) {
        if (payload != null) {
            registry.prepareTagReload(payload.resolve(registry)).apply();
        }
    }

    private static String root(Throwable e) {
        while (e.getCause() != null) {
            e = e.getCause();
        }
        String text = String.valueOf(e);
        return text.length() > 1500 ? text.substring(0, 1500) : text;
    }
}
