package dev.chunkwake.bridge;

import java.util.UUID;
import net.minecraft.network.protocol.Packet;

/** Публичный фасад NMS-моста для {@code net.minecraft.network.Connection}. */
public final class PacketWireAccess {
    private PacketWireAccess() {
    }

    public static byte[] encode(Packet packet) {
        return PacketWire.encode(packet);
    }

    public static boolean send(UUID owner, byte[] wire) {
        return Bridge.sendPacket(owner, wire);
    }

    /** Номер записи встроенного реестра в сети; {@code -1} — такой нет. */
    public static int networkId(String registry, String id) {
        return NETWORK_IDS.computeIfAbsent(registry, Registries::registryLines).indexOf(id);
    }

    private static final java.util.Map<String, java.util.List<String>> NETWORK_IDS =
            new java.util.concurrent.ConcurrentHashMap<>();

    public static void log(String message) {
        Bridge.log(2, message);
    }
}
