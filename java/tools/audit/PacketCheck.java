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

    public static void main(String[] args) throws Exception {
        var out = System.out;
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        int bad = 0;
        for (String file : args) {
            bad += check(Path.of(file), out);
        }
        out.println(bad == 0 ? "packet check: ok" : "packet check: ошибок " + bad);
        out.flush();
        Runtime.getRuntime().halt(bad == 0 ? 0 : 1);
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
        try (var in = new DataInputStream(new BufferedInputStream(Files.newInputStream(file)))) {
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
        return text.length() > 400 ? text.substring(0, 400) : text;
    }
}
