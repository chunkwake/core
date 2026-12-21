package net.minecraft.network;

import io.netty.channel.Channel;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.embedded.EmbeddedChannel;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.Packet;

/**
 * Минимальное NMS {@code Connection}: транспортный фасад для ProtocolLib
 * (TAB/DecentHolograms и инжектор). Реальный ввод-вывод идёт через Rust.
 *
 * <p>В пайплайне есть заглушки {@code encoder}/{@code decoder}: инжектор
 * ProtocolLib ищет именно их, чтобы вставить свои обработчики.
 */
public class Connection {
    public Channel channel;
    /** Исходный EmbeddedChannel: ProtocolLib подменяет {@link #channel}
     *  своим прокси, из-за чего PacketEvents (GrimAC) перестаёт узнавать
     *  канал и кикает игрока. После событий входа возвращаем исходный. */
    private final Channel originalChannel;
    private PacketListener listener;
    /** Алиас, который ищет CraftEngine (ConnectionProxy#setPacketListener). */
    private PacketListener packetListener;
    private java.util.UUID owner;

    public Connection() {
        EmbeddedChannel embedded = new EmbeddedChannel();
        embedded.pipeline().addLast("encoder", new ChannelOutboundHandlerAdapter());
        embedded.pipeline().addLast("decoder", new ChannelInboundHandlerAdapter());
        // `packet_handler` нужен плагинам (DecentHolograms), которые
        // вставляют свои обработчики через addBefore("packet_handler", ...).
        embedded.pipeline().addLast("packet_handler", new ChannelInboundHandlerAdapter());
        this.channel = embedded;
        this.originalChannel = embedded;
    }

    /** Возвращает исходный канал, если плагин подменил поле прокси. */
    public void restoreChannel() {
        if (this.originalChannel != null && this.channel != this.originalChannel) {
            this.channel = this.originalChannel;
            // PacketEvents (GrimAC) в отложенной задаче кикает, если канал
            // открыт и узнать его не удалось. Наш EmbeddedChannel не
            // используется для ввода-вывода (транспорт в Rust), поэтому
            // закрываем его: тогда клиент не выкидывается.
            if (this.originalChannel.isOpen()) {
                this.originalChannel.close();
            }
        }
    }

    public void send(Packet packet) {
        if (this.owner == null || packet == null) {
            return;
        }
        byte[] wire = dev.chunkwake.bridge.PacketWireAccess.encode(packet);
        if (wire != null) {
            dev.chunkwake.bridge.PacketWireAccess.send(this.owner, wire);
        } else {
            dev.chunkwake.bridge.PacketWireAccess.log("nms-wire: unsupported "
                    + packet.getClass().getSimpleName());
        }
    }

    /** {@code Connection.send(Packet, ChannelFutureListener)} (1.21.6+, CraftEngine). */
    public void send(Packet packet, io.netty.channel.ChannelFutureListener listener) {
        this.send(packet);
    }

    /** {@code Connection.send(Packet, ChannelFutureListener, boolean)}. */
    public void send(Packet packet, io.netty.channel.ChannelFutureListener listener,
            boolean flush) {
        this.send(packet);
    }

    /** {@code Connection.handleDisconnection()} (CraftEngine). */
    public void handleDisconnection() {
    }

    public void disconnect(Component reason, boolean flush) {
        this.disconnect(reason);
    }

    /** Игрок-владелец этого соединения (для NMS-моста). */
    public java.util.UUID owner() {
        return this.owner;
    }

    public void setOwner(java.util.UUID owner) {
        this.owner = owner;
    }

    public void read(ChannelHandlerContext context, Packet packet) {
    }

    public void disconnect(Component reason) {
    }

    public PacketListener getPacketListener() {
        return this.listener;
    }

    public void setPacketListener(PacketListener listener) {
        this.listener = listener;
    }
}
