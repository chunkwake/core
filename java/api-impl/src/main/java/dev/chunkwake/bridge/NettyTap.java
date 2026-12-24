package dev.chunkwake.bridge;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import io.netty.channel.Channel;
import io.netty.channel.ChannelFuture;
import io.netty.channel.ChannelHandler;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.ChannelPromise;
import io.netty.channel.DefaultChannelId;
import io.netty.channel.EventLoop;
import io.netty.channel.EventLoopGroup;
import io.netty.channel.embedded.EmbeddedChannel;
import io.netty.util.concurrent.AbstractScheduledEventExecutor;
import io.netty.util.concurrent.Future;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.nio.ByteBuffer;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.locks.ReentrantLock;
import net.minecraft.network.Connection;
import net.minecraft.network.protocol.Packet;
import net.minecraft.server.network.ServerConnectionListener;

/**
 * Netty-канал соединения для плагинов, которые встраиваются в конвейер сервера
 * (PacketEvents и всё, что на нём: GrimAC, AuraSkills, EliteMobs).
 *
 * <p>Сокетом владеет Rust, но пока кто-то вставил обработчик в слушающий канал,
 * каждый распакованный пакет соединения — от рукопожатия до отключения —
 * проходит через канал с ванильными именами обработчиков, в обе стороны. Что
 * вышло из конвейера, то и уходит дальше: пакет можно изменить, отменить или
 * отправить свой. Без таких плагинов соединения сюда не попадают вовсе.
 */
public final class NettyTap {
    /** Номера сессий: выше любых номеров перевода Via, они делят слоты моста. */
    static final long FIRST = 1L << 62;

    private static final AtomicLong IDS = new AtomicLong(FIRST);
    private static final Map<Long, Session> SESSIONS = new ConcurrentHashMap<>();
    private static final Map<UUID, Session> PLAYERS = new ConcurrentHashMap<>();
    private static volatile Listening listening;
    /** Куда уходит вышедшее из конвейера; тесты подставляют своё. */
    static java.util.function.BiConsumer<Integer, ByteBuffer> emitter = ViaBridge::emit;

    private NettyTap() {
    }

    /** Слушающий канал: появляется вместе с {@code MinecraftServer}. */
    private record Listening(ListenChannel channel, ServerConnectionListener owner, ChannelHandler acceptor) {
    }

    /** Заводит слушающий канал в списке сервера. */
    public static void listen(ServerConnectionListener owner) {
        var acceptor = new ChannelInboundHandlerAdapter() {
            @Override public void channelRead(ChannelHandlerContext ctx, Object message) throws Exception {
                if (message instanceof PlayerChannel child) {
                    child.register();
                }
            }
        };
        var channel = new ListenChannel(acceptor);
        owner.channels.add(channel.newSucceededFuture());
        listening = new Listening(channel, owner, acceptor);
    }

    /** Встроился ли кто-то в приём соединений. ProtocolLib обслуживает свой мост. */
    static boolean wanted() {
        Listening at = listening;
        if (at == null) {
            return false;
        }
        for (Map.Entry<String, ChannelHandler> e : at.channel.pipeline()) {
            if (e.getValue() != at.acceptor
                    && !e.getValue().getClass().getName().startsWith("com.comphenix.")) {
                return true;
            }
        }
        return false;
    }

    static boolean owns(long id) {
        return id >= FIRST;
    }

    /** Новое соединение; {@code -1} — встраиваться некому. */
    static long open(String address) throws Exception {
        if (!wanted()) {
            return -1;
        }
        long id = IDS.incrementAndGet();
        Session s = new Session(id, address(address));
        SESSIONS.put(id, s);
        listening.owner.nmsConnections.add(s.connection);
        // Как у приёма netty: конвейер готов, регистрацию ведёт слушающий канал.
        listening.channel.pipeline().fireChannelRead(s.channel);
        if (!s.channel.isRegistered()) {
            s.channel.register();
        }
        return id;
    }

    static boolean translate(long id, int direction, byte[] packet) {
        Session s = SESSIONS.get(id);
        if (s == null) {
            return false;
        }
        s.loop.run(() -> {
            s.track(direction, packet);
            ByteBuf data = Unpooled.buffer(packet.length + 64).writeBytes(packet);
            if (direction == ViaHost.CLIENTBOUND) {
                s.channel.writeAndFlush(data);
            } else {
                s.channel.pipeline().fireChannelRead(data);
            }
        }, s::deliver);
        return s.alive();
    }

    static boolean poll(long id) {
        Session s = SESSIONS.get(id);
        if (s == null) {
            return false;
        }
        if (s.loop.idle() && s.out.isEmpty() && s.channel.isOpen()) {
            return true;
        }
        s.loop.run(() -> { }, s::deliver);
        return s.alive();
    }

    static void close(long id) {
        Session s = SESSIONS.remove(id);
        if (s == null) {
            return;
        }
        if (s.player != null) {
            PLAYERS.remove(s.player, s);
        }
        listening.owner.nmsConnections.remove(s.connection);
        s.loop.run(s.channel::close, () -> { });
    }

    /** Соединение игрока: своё при живом канале, иначе заглушка без обмена. */
    public static Connection connection(UUID player) {
        Session s = player == null ? null : PLAYERS.get(player);
        return s == null ? new Connection() : s.connection;
    }

    /** Чей это адрес: до создания игрока, чтобы его соединение было настоящим. */
    static void bind(InetSocketAddress address, UUID player) {
        if (PLAYERS.containsKey(player)) {
            return;
        }
        for (Session s : SESSIONS.values()) {
            if (s.player == null && s.address.equals(address)) {
                s.bind(player);
                return;
            }
        }
    }

    static InetSocketAddress address(String text) {
        int colon = text.lastIndexOf(':');
        String host = text.substring(0, colon).replace("[", "").replace("]", "");
        return new InetSocketAddress(host, Integer.parseInt(text.substring(colon + 1)));
    }

    /** Пакет, вышедший из конвейера. */
    private record Out(int direction, byte[] data) {
    }

    private static final class Session {
        final long id;
        final InetSocketAddress address;
        final Loop loop = new Loop(this);
        /** Вышедшее из конвейера, под замком цикла; в Rust уходит из его вызова. */
        final ConcurrentLinkedQueue<Out> out = new ConcurrentLinkedQueue<>();
        final PlayerChannel channel;
        final Connection connection;
        volatile UUID player;
        /** 0 — рукопожатие, 1 — вход, 2 — дальше. */
        private int stage;

        Session(long id, InetSocketAddress address) {
            this.id = id;
            this.address = address;
            this.channel = new PlayerChannel(this);
            this.connection = new Connection(channel);
            var pipe = channel.pipeline();
            pipe.addLast("timeout", new ChannelInboundHandlerAdapter());
            pipe.addLast("splitter", new ChannelInboundHandlerAdapter());
            pipe.addLast("decoder", new ChannelInboundHandlerAdapter());
            pipe.addLast("prepender", new ChannelOutboundHandlerAdapter());
            pipe.addLast("encoder", new Encoder());
            pipe.addLast("packet_handler", connection);
        }

        boolean alive() {
            if (channel.isOpen()) {
                return true;
            }
            emitter.accept(ViaHost.CLOSED, ByteBuffer.wrap("closed by a plugin".getBytes(
                    java.nio.charset.StandardCharsets.UTF_8)));
            return false;
        }

        /** Отдаёт накопленное потоку Rust, который сейчас в вызове. */
        void deliver() {
            for (Out p; (p = out.poll()) != null; ) {
                emitter.accept(p.direction, ByteBuffer.wrap(p.data));
            }
        }

        void bind(UUID id) {
            player = id;
            connection.setOwner(id);
            PLAYERS.put(id, this);
        }

        /** UUID игрока виден в {@code login_finished}: первый clientbound 2 во время входа. */
        void track(int direction, byte[] packet) {
            if (stage == 0 && direction == ViaHost.SERVERBOUND) {
                stage = 1;
            } else if (stage == 1 && direction == ViaHost.CLIENTBOUND && packet.length > 17 && packet[0] == 2) {
                stage = 2;
                ByteBuffer id = ByteBuffer.wrap(packet, 1, 16);
                if (player == null) {
                    bind(new UUID(id.getLong(), id.getLong()));
                }
            }
        }
    }

    /** Слушающий канал: PacketEvents ждёт от него обычного конвейера. */
    static final class ListenChannel extends EmbeddedChannel {
        ListenChannel(ChannelHandler acceptor) {
            super(acceptor);
        }
    }

    /** Канал игрока. Имя класса не «EmbeddedChannel»: такие PacketEvents считает поддельными. */
    static final class PlayerChannel extends EmbeddedChannel {
        private final Session session;

        PlayerChannel(Session session) {
            super(DefaultChannelId.newInstance(), false, false);
            this.session = session;
        }

        @Override public EventLoop eventLoop() {
            return session == null ? super.eventLoop() : session.loop;
        }

        @Override protected SocketAddress remoteAddress0() {
            return session == null ? null : session.address;
        }

        @Override public SocketAddress remoteAddress() {
            return session == null ? null : session.address;
        }

        @Override protected void handleOutboundMessage(Object message) {
            push(ViaHost.CLIENTBOUND, message);
        }

        @Override protected void handleInboundMessage(Object message) {
            push(ViaHost.SERVERBOUND, message);
        }

        void push(int direction, Object message) {
            if (message instanceof ByteBuf data) {
                if (data.isReadable()) {
                    byte[] bytes = new byte[data.readableBytes()];
                    data.readBytes(bytes);
                    session.out.add(new Out(direction, bytes));
                }
                data.release();
            }
        }
    }

    /** Пакет дошёл до обработчика сервера ({@code packet_handler}). */
    public static boolean handled(Channel channel, Object message) {
        if (channel instanceof PlayerChannel p && message instanceof ByteBuf) {
            p.push(ViaHost.SERVERBOUND, message);
            return true;
        }
        return false;
    }

    /** {@code encoder}: объекты NMS-пакетов, которые плагин пишет в канал сам, — в байты. */
    private static final class Encoder extends ChannelOutboundHandlerAdapter {
        @Override public void write(ChannelHandlerContext ctx, Object message, ChannelPromise promise) {
            if (!(message instanceof Packet<?> packet)) {
                ctx.write(message, promise);
                return;
            }
            byte[] wire = PacketWireAccess.encode(packet);
            if (wire == null) {
                PacketWireAccess.log("nms-wire: unsupported " + packet.getClass().getSimpleName());
                promise.trySuccess();
                return;
            }
            ctx.write(Unpooled.buffer(wire.length + 64).writeBytes(wire), promise);
        }
    }

    /**
     * Цикл событий канала без своего потока: «в цикле» тот, кто держит замок.
     * Поток соединения Rust берёт его на каждый пакет; задачи плагинов
     * выполняются сразу, если канал свободен, или по его освобождении.
     */
    private static final class Loop extends AbstractScheduledEventExecutor implements EventLoop {
        private final Session session;
        private final ReentrantLock lock = new ReentrantLock();
        private final ConcurrentLinkedQueue<Runnable> tasks = new ConcurrentLinkedQueue<>();

        Loop(Session session) {
            this.session = session;
        }

        boolean idle() {
            return tasks.isEmpty() && !lock.isLocked() && !hasScheduled();
        }

        private boolean hasScheduled() {
            lock.lock();
            try {
                return hasScheduledTasks();
            } finally {
                lock.unlock();
            }
        }

        /** Вызов из Rust: работа, задачи и {@code after} под одним замком. */
        void run(Runnable work, Runnable after) {
            lock.lock();
            try {
                safely(work);
                drain();
                after.run();
            } finally {
                lock.unlock();
            }
            spare();
        }

        private void drain() {
            fetchScheduled();
            for (Runnable task; (task = tasks.poll()) != null; ) {
                safely(task);
            }
        }

        private void fetchScheduled() {
            for (Runnable due; (due = pollScheduledTask()) != null; ) {
                tasks.add(due);
            }
        }

        private static void safely(Runnable task) {
            try {
                task.run();
            } catch (Throwable t) {
                Bridge.log(1, "netty: task failed: " + t);
            }
        }

        /** Задачи, оставшиеся без исполнителя, — если замок свободен. */
        private void spare() {
            boolean ran = false;
            while (!tasks.isEmpty() && !lock.isHeldByCurrentThread() && lock.tryLock()) {
                try {
                    drain();
                    ran = true;
                } finally {
                    lock.unlock();
                }
            }
            if (ran && (!session.out.isEmpty() || !session.channel.isOpen()) && session.player != null) {
                // Отправленное плагином само до сокета не дойдёт: будим сессию.
                Bridge.playerControl(session.player, "wake");
            }
        }

        @Override public void execute(Runnable task) {
            tasks.add(task);
            spare();
        }

        @Override public boolean inEventLoop(Thread thread) {
            return thread == Thread.currentThread() && lock.isHeldByCurrentThread();
        }

        @Override public EventLoopGroup parent() { return null; }
        @Override public EventLoop next() { return this; }

        @Override public ChannelFuture register(Channel channel) {
            throw new UnsupportedOperationException();
        }

        @Override public ChannelFuture register(ChannelPromise promise) {
            throw new UnsupportedOperationException();
        }

        @Override @Deprecated public ChannelFuture register(Channel channel, ChannelPromise promise) {
            throw new UnsupportedOperationException();
        }

        @Override public boolean isShuttingDown() { return false; }
        @Override public boolean isShutdown() { return false; }
        @Override public boolean isTerminated() { return false; }
        @Override public boolean awaitTermination(long time, TimeUnit unit) { return false; }
        @Override @Deprecated public void shutdown() { }
        @Override public Future<?> terminationFuture() { return newPromise(); }

        @Override public Future<?> shutdownGracefully(long quiet, long timeout, TimeUnit unit) {
            return newSucceededFuture(null);
        }
    }
}
