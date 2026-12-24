package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import io.netty.channel.Channel;
import io.netty.channel.ChannelDuplexHandler;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelPromise;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.atomic.AtomicReference;
import net.minecraft.server.network.ServerConnectionListener;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** Канал соединения для плагинов, встраивающихся в конвейер так, как это делает PacketEvents. */
class NettyTapTest {
    private static final int IN = ViaHost.SERVERBOUND, OUT = ViaHost.CLIENTBOUND;

    private final List<String> emitted = new ArrayList<>();
    private final List<String> seen = new ArrayList<>();
    private final AtomicReference<Channel> child = new AtomicReference<>();
    private ServerConnectionListener listener;

    @BeforeEach
    void setUp() {
        listener = new ServerConnectionListener();
        NettyTap.emitter = (direction, data) -> {
            byte[] bytes = new byte[data.remaining()];
            data.get(bytes);
            emitted.add(direction + ":" + java.util.HexFormat.of().formatHex(bytes));
        };
    }

    /** Обработчик в слушающем канале, который ждёт регистрации и встаёт у декодера и кодера. */
    private void inject() {
        listener.channels.getFirst().channel().pipeline().addFirst("plugin", new ChannelInboundHandlerAdapter() {
            @Override public void channelRead(ChannelHandlerContext ctx, Object message) throws Exception {
                ((Channel) message).pipeline().addLast("init", new ChannelInboundHandlerAdapter() {
                    @Override public void channelRegistered(ChannelHandlerContext at) {
                        var pipe = at.pipeline();
                        assertTrue(pipe.names().containsAll(List.of("splitter", "decoder", "encoder",
                                "packet_handler")));
                        pipe.addBefore("decoder", "tap-in", new ChannelInboundHandlerAdapter() {
                            @Override public void channelRead(ChannelHandlerContext c, Object m) {
                                see("in", c, (ByteBuf) m, null);
                            }
                        });
                        pipe.addBefore("encoder", "tap-out", new ChannelDuplexHandler() {
                            @Override public void write(ChannelHandlerContext c, Object m, ChannelPromise p) {
                                see("out", c, (ByteBuf) m, p);
                            }
                        });
                        child.set(at.channel());
                        pipe.remove(this);
                        pipe.fireChannelRegistered();
                    }
                });
                super.channelRead(ctx, message);
            }
        });
    }

    /** 0x50 — отменить, 0x51 — заменить на 0x61, прочее пропустить. */
    private void see(String where, ChannelHandlerContext c, ByteBuf data, ChannelPromise p) {
        int first = data.getByte(0);
        seen.add(where + ":" + Integer.toHexString(first));
        if (first == 0x50) {
            data.release();
            if (p != null) {
                p.trySuccess();
            }
            return;
        }
        if (first == 0x51) {
            data.setByte(0, 0x61).writeByte(9);
        }
        if (p == null) {
            c.fireChannelRead(data);
        } else {
            c.write(data, p);
        }
    }

    @Test
    void withoutAnInjectorConnectionsBypassTheChannel() {
        assertFalse(NettyTap.wanted());
    }

    @Test
    void anInjectorSeesChangesAndCancelsPacketsBothWays() throws Exception {
        inject();
        assertTrue(NettyTap.wanted());
        long id = NettyTap.open("127.0.0.1:5000");
        assertTrue(NettyTap.owns(id));
        assertEquals(new InetSocketAddress("127.0.0.1", 5000), child.get().remoteAddress());
        assertTrue(NettyTap.translate(id, IN, new byte[] {0, 7}));
        assertTrue(NettyTap.translate(id, IN, new byte[] {0x50}));
        assertTrue(NettyTap.translate(id, IN, new byte[] {0x51, 1}));
        assertTrue(NettyTap.translate(id, OUT, new byte[] {0x52}));
        assertTrue(NettyTap.translate(id, OUT, new byte[] {0x50}));
        assertTrue(NettyTap.translate(id, OUT, new byte[] {0x51}));
        assertEquals(List.of("in:0", "in:50", "in:51", "out:52", "out:50", "out:51"), seen);
        assertEquals(List.of(IN + ":0007", IN + ":610109", OUT + ":52", OUT + ":6109"), emitted);
        NettyTap.close(id);
        assertFalse(child.get().isOpen());
        assertFalse(NettyTap.poll(id));
    }

    @Test
    void whatAPluginSendsItselfWaitsForTheNextTurn() throws Exception {
        inject();
        long id = NettyTap.open("127.0.0.1:5001");
        // Мимо собственного обработчика, как `sendPacketSilently`, и из своего потока.
        Thread plugin = new Thread(() -> child.get().pipeline().context("tap-out")
                .writeAndFlush(Unpooled.wrappedBuffer(new byte[] {0x33})));
        plugin.start();
        plugin.join();
        child.get().writeAndFlush(Unpooled.wrappedBuffer(new byte[] {0x34})).sync();
        assertTrue(emitted.isEmpty());
        assertTrue(NettyTap.poll(id));
        assertEquals(List.of(OUT + ":33", OUT + ":34"), emitted);
        assertEquals(List.of("out:34"), seen);
        // И пакет от имени клиента.
        child.get().eventLoop().execute(() -> child.get().pipeline().context("decoder")
                .fireChannelRead(Unpooled.wrappedBuffer(new byte[] {0x35})));
        assertTrue(NettyTap.poll(id));
        assertEquals(IN + ":35", emitted.getLast());
        NettyTap.close(id);
    }

    @Test
    void thePlayerGetsTheSameConnection() throws Exception {
        inject();
        long id = NettyTap.open("127.0.0.1:5002");
        UUID player = new UUID(1, 2);
        NettyTap.translate(id, IN, new byte[] {0, 1});
        NettyTap.translate(id, IN, new byte[] {0, 2});
        byte[] finished = new byte[20];
        finished[0] = 2;
        java.nio.ByteBuffer.wrap(finished, 1, 16).putLong(1).putLong(2);
        NettyTap.translate(id, OUT, finished);
        var connection = NettyTap.connection(player);
        assertSame(child.get(), connection.channel);
        assertSame(connection, child.get().pipeline().get("packet_handler"));
        assertEquals(player, connection.owner());
        assertTrue(listener.nmsConnections.contains(connection));
        connection.restoreChannel();
        assertTrue(child.get().isOpen());
        NettyTap.close(id);
        assertFalse(listener.nmsConnections.contains(connection));
        assertArrayEquals(new Object[0], listener.nmsConnections.toArray());
    }

    @Test
    void aClosedChannelEndsTheConnection() throws Exception {
        inject();
        long id = NettyTap.open("127.0.0.1:5003");
        child.get().close();
        assertFalse(NettyTap.poll(id));
        assertTrue(emitted.getLast().startsWith(ViaHost.CLOSED + ":"));
        NettyTap.close(id);
    }
}
