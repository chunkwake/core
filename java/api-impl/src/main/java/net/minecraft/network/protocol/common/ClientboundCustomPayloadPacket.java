package net.minecraft.network.protocol.common;

import net.minecraft.network.protocol.common.custom.CustomPacketPayload;

/** NMS {@code ClientboundCustomPayloadPacket} (Emotecraft). */
public class ClientboundCustomPayloadPacket
        implements net.minecraft.network.protocol.Packet<net.minecraft.network.PacketListener> {
    private final CustomPacketPayload payload;

    public ClientboundCustomPayloadPacket(CustomPacketPayload payload) {
        this.payload = payload;
    }

    public CustomPacketPayload payload() {
        return this.payload;
    }
}
