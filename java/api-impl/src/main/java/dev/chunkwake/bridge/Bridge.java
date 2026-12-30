package dev.chunkwake.bridge;

import java.io.File;
import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.nio.charset.StandardCharsets;
import java.util.UUID;
import java.util.logging.Level;
import java.util.logging.Logger;

import static java.lang.foreign.ValueLayout.ADDRESS;
import static java.lang.foreign.ValueLayout.JAVA_DOUBLE;
import static java.lang.foreign.ValueLayout.JAVA_INT;
import static java.lang.foreign.ValueLayout.JAVA_LONG;

/**
 * Точка входа из Rust. Rust создаёт JVM и один раз вызывает {@link #boot(long)}
 * с адресом таблицы слотов (u64). Дальше всё общение — через FFM: Java кладёт в
 * таблицу адреса upcall-стабов, Rust — адреса своих функций (downcall).
 *
 * <p>Раскладка таблицы совпадает с {@code crates/bridge/src/table.rs}.
 */
public final class Bridge {
    // Rust → Java (заполняет Java).
    static final int UP_ENABLE = 0;
    static final int UP_TICK = 1;
    static final int UP_JOIN = 2;
    static final int UP_QUIT = 3;
    static final int UP_BLOCK_BREAK = 4;
    static final int UP_COMMAND = 5;
    // Java → Rust (заполняет Rust).
    static final int DOWN_SEND_MESSAGE = 6;
    static final int DOWN_BROADCAST = 7;
    static final int DOWN_LOG = 8;
    // Общая память: Java пишет, Rust читает без вызова.
    static final int FLAG_HAS_TASKS = 9;
    static final int FLAG_LISTENERS = 10;
    // Параметры запуска (заполняет Rust).
    static final int ARG_PLUGINS_DIR = 11;
    static final int ARG_PLUGINS_DIR_LEN = 12;
    static final int DOWN_SET_COMMANDS = 13;
    static final int DOWN_OP_LEVEL = 14;
    static final int DOWN_SET_OP = 15;
    static final int UP_EVENT = 16;
    static final int DOWN_PLAYER_STATE = 17;
    static final int DOWN_PLAYER_CONTROL = 18;
    static final int ARG_ITEMS = 19;
    static final int ARG_ITEMS_LEN = 20;
    static final int DOWN_WORLD = 21;
    static final int UP_DISABLE = 22;
    static final int DOWN_PLAYER_VERSION = 23;
    static final int ARG_WORLD_DIR = 24;
    static final int ARG_WORLD_DIR_LEN = 25;
    static final int UP_VIA_OPEN = 26;
    static final int UP_VIA = 27;
    static final int UP_VIA_POLL = 28;
    static final int UP_VIA_CLOSE = 29;
    /** «Версия» соединения, которое просит канал {@link NettyTap}, а не перевод. */
    static final int TAP_PROTOCOL = -1;
    /** Вопрос «загружена ли Via и знает ли она наш протокол». */
    static final int VIA_PRESENT = -2;
    static final int UP_PACKET = 31;
    static final int FLAG_PACKETS = 32;
    static final int DOWN_VIA_EMIT = 30;
    static final int DOWN_SEND_PACKET = 33;
    static final int ARG_DATA_DIR = 34;
    static final int ARG_DATA_DIR_LEN = 35;
    static final int FLAG_TICK_EVENTS = 36;
    static final int FLAG_LISTENERS2 = 37;
    static final int UP_JFR_START = 38;
    static final int UP_JFR_STOP = 39;
    /** Слова маски слушателей с третьего: по 64 события на слот. */
    static final int FLAG_LISTENERS3 = 40;
    /** Числовые вызовы блоков (см. {@link BlockStates}). */
    static final int DOWN_BLOCK = FLAG_LISTENERS3 + EventTable.WORDS - 2;
    static final int DOWN_SET_BLOCK = DOWN_BLOCK + 1;
    /** {@code bootstrap} плагинов до загрузки реестров ядром. */
    static final int UP_BOOTSTRAP = DOWN_SET_BLOCK + 1;
    static final int SLOTS = UP_BOOTSTRAP + 1;

    /** События с ответом ({@code chunkwake_net::live::Event}). */
    static final int EVENT_DAMAGE = 1, EVENT_DEATH = 2, EVENT_DROP = 3, EVENT_PICKUP = 4, EVENT_GAME_MODE = 5,
            EVENT_CHAT = 6, EVENT_COMMAND_PRE = 7, EVENT_TAB_COMPLETE = 8, EVENT_PLACE = 9, EVENT_MOVE = 10,
            EVENT_INTERACT = 11, EVENT_POTION = 12, EVENT_PREPARE_ENCHANT = 13, EVENT_ENCHANT = 14,
            EVENT_PICKUP_XP = 15, EVENT_MEND = 16, EVENT_EXP_CHANGE = 17,
            EVENT_REDSTONE = 18, EVENT_PISTON = 19, EVENT_MOVE_ITEM = 20, EVENT_HOPPER_PICKUP = 21,
            EVENT_DISPENSE = 22, EVENT_BUCKET = 23, EVENT_PICKUP_ARROW = 24,
            EVENT_SHOOT_BOW = 25, EVENT_INVENTORY_CLICK = 26, EVENT_INVENTORY_CLOSE = 27,
            EVENT_MOB_DAMAGE = 28, EVENT_MOB_DEATH = 29, EVENT_INTERACT_ENTITY = 30, EVENT_CREATURE_SPAWN = 31,
            EVENT_BREED = 32, EVENT_SHEAR = 33, EVENT_CAMPFIRE_START = 34, EVENT_COOK = 35,
            EVENT_PREPARE_GRINDSTONE = 36, EVENT_PLUGIN_MESSAGE = 37,
            EVENT_PRE_LOGIN = 38, EVENT_LOGIN = 39, EVENT_KICK = 40, EVENT_RESPAWN = 41, EVENT_TELEPORT = 42,
            EVENT_ITEM_HELD = 43, EVENT_TOGGLE_SNEAK = 44, EVENT_TOGGLE_SPRINT = 45, EVENT_CHANGED_WORLD = 46,
            EVENT_SIGN_UNCHECKED = 47, EVENT_SIGN_CHANGE = 48, EVENT_OPEN_SIGN = 49,
            EVENT_EDIT_BOOK = 50, EVENT_SLIME_SPLIT = 51, EVENT_CHUNK_LOAD = 52,
            EVENT_INVENTORY_OPEN = 53, EVENT_RESOURCE_PACK = 54, EVENT_SWAP_HANDS = 55, EVENT_CONSUME = 56, EVENT_FOOD_LEVEL = 57,
            EVENT_WEATHER_CHANGE = 58, EVENT_THUNDER_CHANGE = 59, EVENT_IGNITE = 60, EVENT_BURN = 61,
            EVENT_PROJECTILE_LAUNCH = 62, EVENT_BED_ENTER = 63, EVENT_LEAVES_DECAY = 64, EVENT_PROJECTILE_HIT = 65,
            EVENT_VEHICLE_ENTER = 66, EVENT_VEHICLE_EXIT = 67,
            EVENT_HANGING_PLACE = 68, EVENT_HANGING_BREAK = 69,
            EVENT_ENTITY_TARGET = 70, EVENT_CHUNK_GENERATOR = 71, EVENT_VILLAGER_REPLENISH = 72,
            EVENT_PHANTOM_PRE_SPAWN = 73;

    /** Биты маски слушателей. */
    static final long LISTEN_JOIN = 1, LISTEN_QUIT = 2, LISTEN_BLOCK_BREAK = 4;
    /** Бит события {@code kind}: {@code 4 << kind}. */
    /** Бит события {@code kind} от 62 и дальше: {@code 1 << (kind - 62)} в {@link #FLAG_LISTENERS2}. */
    static long listenBit2(int kind) {
        return 1L << (kind - 62);
    }

    static long listenBit(int kind) {
        return 4L << kind;
    }

    static MemorySegment table;
    static MethodHandle sendMessage, broadcast, log, setCommands, opLevel, setOp, playerState, playerVersion, playerControl, world, sendPacket;
    static MethodHandle viaEmit;

    /**
     * Самые частые вызовы: {@code static final} дескриптор JIT встраивает, а
     * обычное статическое поле — нет. Класс грузится при первом вызове, уже
     * после {@link #boot}.
     */
    private static final class Hot {
        static final MethodHandle WORLD = world;
        static final MethodHandle PLAYER_STATE = playerState;
        static final MethodHandle PLAYER_VERSION = playerVersion;
    }
    /** ViaVersion как библиотека; {@code null} — Via в `plugins/` нет. */
    static ViaHost via;
    static ChunkwakeServer server;

    private Bridge() {}

    /** Вызывается из Rust один раз в потоке плагинов. */
    public static void boot(long tableAddress) {
        // Плагины (DecentHolograms) форматируют координаты через %.3f и пишут
        // их в YAML; в локали с десятичной запятой получается
        // `world:8,500:-59,000:8,500`, что потом не читается. Paper-серверы
        // живут с локалью системы, но для совместимости берём en-US.
        if (!"en".equalsIgnoreCase(java.util.Locale.getDefault().getLanguage())) {
            java.util.Locale.setDefault(java.util.Locale.US);
        }
        table = MemorySegment.ofAddress(tableAddress).reinterpret(SLOTS * 8L);
        // Флаг «есть clientbound-слушатели» обновляем из отдельного потока:
        // ProtocolLib может зарегистрировать слушателя в любой момент, а
        // тик Java-планировщика бывает пустым.
        Thread protocolFlag = new Thread(() -> {
            while (true) {
                try {
                    Thread.sleep(500L);
                    table.setAtIndex(JAVA_LONG, FLAG_PACKETS,
                            ProtocolBridge.hasSending() ? 1L : 0L);
                } catch (InterruptedException stopped) {
                    return;
                } catch (Throwable ignored) {
                    // ProtocolLib ещё не загрузился — попробуем позже.
                }
            }
        }, "chunkwake-protocol-flag");
        protocolFlag.setDaemon(true);
        protocolFlag.start();
        Linker linker = Linker.nativeLinker();
        sendMessage = down(linker, DOWN_SEND_MESSAGE,
                FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        broadcast = down(linker, DOWN_BROADCAST, FunctionDescriptor.ofVoid(ADDRESS, JAVA_INT));
        log = down(linker, DOWN_LOG, FunctionDescriptor.ofVoid(JAVA_INT, ADDRESS, JAVA_INT));
        setCommands = down(linker, DOWN_SET_COMMANDS, FunctionDescriptor.ofVoid(ADDRESS, JAVA_INT));
        opLevel = down(linker, DOWN_OP_LEVEL, FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG));
        setOp = down(linker, DOWN_SET_OP, FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG, JAVA_INT));
        playerState = down(linker, DOWN_PLAYER_STATE,
                FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        playerVersion = down(linker, DOWN_PLAYER_VERSION,
                FunctionDescriptor.of(JAVA_LONG, JAVA_LONG, JAVA_LONG));
        playerControl = down(linker, DOWN_PLAYER_CONTROL,
                FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        world = down(linker, DOWN_WORLD, FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT, ADDRESS, JAVA_INT));
        sendPacket = down(linker, DOWN_SEND_PACKET,
                FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        // Результат перевода: Java отдаёт буфер Netty как есть (бывает и в куче),
        // Rust копирует его в свой коллектор и в JVM не возвращается.
        viaEmit = linker.downcallHandle(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, DOWN_VIA_EMIT)),
                FunctionDescriptor.ofVoid(JAVA_INT, ADDRESS, JAVA_INT), Linker.Option.critical(true));
        NativeLog.install();
        VanillaBootstrap.start();

        up(linker, UP_ENABLE, "enable", FunctionDescriptor.of(JAVA_INT));
        up(linker, UP_BOOTSTRAP, "bootstrap", FunctionDescriptor.of(JAVA_INT));
        up(linker, UP_DISABLE, "disable", FunctionDescriptor.of(JAVA_INT));
        up(linker, UP_TICK, "tick", FunctionDescriptor.ofVoid(JAVA_DOUBLE));
        up(linker, UP_JOIN, "join", FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        up(linker, UP_QUIT, "quit", FunctionDescriptor.ofVoid(JAVA_LONG, JAVA_LONG));
        up(linker, UP_BLOCK_BREAK, "blockBreak", FunctionDescriptor.of(JAVA_INT,
                JAVA_LONG, JAVA_LONG, JAVA_INT, JAVA_INT, JAVA_INT, ADDRESS, JAVA_INT));
        up(linker, UP_COMMAND, "command",
                FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT));
        up(linker, UP_EVENT, "event", FunctionDescriptor.of(JAVA_INT,
                JAVA_INT, JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT, ADDRESS, JAVA_INT));
        up(linker, UP_PACKET, "packet", FunctionDescriptor.of(JAVA_INT,
                JAVA_LONG, JAVA_LONG, ADDRESS, JAVA_INT, ADDRESS, JAVA_INT, ADDRESS, JAVA_INT));
        installTranslation();
        up(linker, UP_JFR_START, "jfrStart", FunctionDescriptor.of(JAVA_INT));
        up(linker, UP_JFR_STOP, "jfrStop", FunctionDescriptor.of(JAVA_INT, ADDRESS, JAVA_INT));
    }

    static MethodHandle down(int slot, FunctionDescriptor fd) {
        return down(Linker.nativeLinker(), slot, fd);
    }

    private static MethodHandle down(Linker linker, int slot, FunctionDescriptor fd) {
        return linker.downcallHandle(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, slot)), fd);
    }

    private static void up(Linker linker, int slot, String name, FunctionDescriptor fd) {
        try {
            MethodHandle target = MethodHandles.lookup().findStatic(Bridge.class, name, fd.toMethodType());
            MemorySegment stub = linker.upcallStub(target, fd, Arena.global());
            table.setAtIndex(JAVA_LONG, slot, stub.address());
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }

    /**
     * Ставит слоты перевода протокола: с этого момента Rust шлёт пакеты
     * клиентов других версий в {@code host}. Зовётся из {@code enable()},
     * до возврата в Rust — тот читает слоты после старта плагинов.
     */
    static void installVia(ViaHost host) {
        via = host;
    }

    /** Слоты общие у Via и {@link NettyTap}: чья сессия, видно по номеру. */
    private static void installTranslation() {
        Linker linker = Linker.nativeLinker();
        up(linker, UP_VIA_OPEN, "viaOpen", FunctionDescriptor.of(JAVA_LONG, JAVA_INT, ADDRESS, JAVA_INT));
        up(linker, UP_VIA, "viaTranslate", FunctionDescriptor.of(JAVA_INT, JAVA_LONG, JAVA_INT, ADDRESS, JAVA_INT));
        up(linker, UP_VIA_POLL, "viaPoll", FunctionDescriptor.of(JAVA_INT, JAVA_LONG));
        up(linker, UP_VIA_CLOSE, "viaClose", FunctionDescriptor.ofVoid(JAVA_LONG));
    }

    // Перевод зовётся из потоков соединений Rust (не из потока плагинов).

    static long viaOpen(int protocol, MemorySegment address, int len) {
        try {
            if (protocol == TAP_PROTOCOL) {
                return NettyTap.open(string(address, len));
            }
            if (via == null || protocol == VIA_PRESENT) {
                return via != null && via.ready() ? 1 : -1;
            }
            return via.open(protocol, string(address, len));
        } catch (Throwable t) {
            Logger.getLogger("ViaVersion").log(Level.SEVERE, "opening a translated connection failed", t);
            return -1;
        }
    }

    static int viaTranslate(long id, int direction, MemorySegment packet, int len) {
        try {
            byte[] bytes = packet.reinterpret(len).toArray(java.lang.foreign.ValueLayout.JAVA_BYTE);
            return (NettyTap.owns(id) ? NettyTap.translate(id, direction, bytes)
                    : via.translate(id, direction, bytes)) ? 0 : 1;
        } catch (Throwable t) {
            Logger.getLogger("ViaVersion").log(Level.SEVERE, "translation failed", t);
            return 1;
        }
    }

    static int viaPoll(long id) {
        try {
            return (NettyTap.owns(id) ? NettyTap.poll(id) : via.poll(id)) ? 0 : 1;
        } catch (Throwable t) {
            Logger.getLogger("ViaVersion").log(Level.SEVERE, "translation failed", t);
            return 1;
        }
    }

    static void viaClose(long id) {
        try {
            if (NettyTap.owns(id)) {
                NettyTap.close(id);
            } else {
                via.close(id);
            }
        } catch (Throwable t) {
            Logger.getLogger("ViaVersion").log(Level.WARNING, "closing a translated connection failed", t);
        }
    }

    /** Пакет-результат в коллектор Rust (только внутри вызова перевода). */
    static void viaEmit(int direction, java.nio.ByteBuffer data) {
        MemorySegment segment = MemorySegment.ofBuffer(data);
        try {
            viaEmit.invokeExact(direction, segment, (int) segment.byteSize());
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    // --- upcalls: исключение из upcall роняет JVM, поэтому всё ловим ---

    static int enable() {
        try {
            String dir = string(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, ARG_PLUGINS_DIR)),
                    (int) table.getAtIndex(JAVA_LONG, ARG_PLUGINS_DIR_LEN));
            Registries.loadItems(string(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, ARG_ITEMS)),
                    (int) table.getAtIndex(JAVA_LONG, ARG_ITEMS_LEN)));
            String world = string(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, ARG_WORLD_DIR)),
                    (int) table.getAtIndex(JAVA_LONG, ARG_WORLD_DIR_LEN));
            String data = string(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, ARG_DATA_DIR)),
                    (int) table.getAtIndex(JAVA_LONG, ARG_DATA_DIR_LEN));
            startServer(world, data);
            return server.loadAndEnable(new File(dir));
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "plugin startup failed", t);
            return -1;
        }
    }

    /** Сервер плагинов: один на оба вызова ({@code bootstrap} и {@code enable}). */
    private static void startServer(String world, String data) {
        if (server != null) {
            return;
        }
        // NMS-реестр блоков из данных генератора (Orebfuscator/теги).
        BlockBootstrap.load(data.isEmpty() ? null : java.nio.file.Path.of(data));
        Registries.loadDefaultItems();
        server = new ChunkwakeServer(java.nio.file.Path.of(world));
    }

    private static String argument(int address, int length) {
        return string(MemorySegment.ofAddress(table.getAtIndex(JAVA_LONG, address)),
                (int) table.getAtIndex(JAVA_LONG, length));
    }

    /**
     * {@code bootstrap} плагинов и {@code RegistryEvents} до загрузки реестров.
     * Новые и изменённые записи пишутся в файл в каталоге мира; 1 — файл записан,
     * 0 — менять нечего, -1 — сбой.
     */
    static int bootstrap() {
        try {
            String world = argument(ARG_WORLD_DIR, ARG_WORLD_DIR_LEN);
            String data = argument(ARG_DATA_DIR, ARG_DATA_DIR_LEN);
            startServer(world, data);
            String out = server.bootstrapRegistries(new File(argument(ARG_PLUGINS_DIR, ARG_PLUGINS_DIR_LEN)),
                    java.nio.file.Path.of(data), java.nio.file.Path.of(world));
            if (out == null) {
                return 0;
            }
            java.nio.file.Path file = java.nio.file.Path.of(world, ".chunkwake-registry-entries.json");
            java.nio.file.Files.createDirectories(file.getParent());
            java.nio.file.Files.writeString(file, out);
            return 1;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "plugin bootstrap failed", t);
            return -1;
        }
    }

    static int disable() {
        try {
            server.disablePlugins();
            return 1;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "plugin shutdown failed", t);
            return 0;
        }
    }

    /** Как часто пишутся данные, которые плагины держат в {@code SavedDataStorage}. */
    private static final int PLUGIN_DATA_SAVE_TICKS = 6000;

    static void tick(double durationMs) {
        long started = System.nanoTime();
        try {
            table.setAtIndex(JAVA_LONG, FLAG_PACKETS,
                    ProtocolBridge.hasSending() ? 1L : 0L);
            int tickNumber = TickEvents.start(server.api.getPluginManager());
            server.scheduler().tick();
            ChunkEvents.tick(server.api.getPluginManager());
            MapViewImpl.tick();
            ScoreboardImpl.flush(server);
            if (tickNumber % PLUGIN_DATA_SAVE_TICKS == 0) {
                net.minecraft.server.MinecraftServer.getServer().savePluginData();
            }
            double javaMs = (System.nanoTime() - started) / 1_000_000.0;
            TickEvents.end(server.api.getPluginManager(), tickNumber, durationMs + javaMs);
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "tick failed", t);
        }
    }

    /**
     * Clientbound-пакет Rust → ProtocolLib. 0 - без изменений, >0 - длина
     * изменённых байтов в {@code out}, -1 - пакет отменён.
     */
    static int packet(long hi, long lo, MemorySegment name, int nameLen,
            MemorySegment data, int len, MemorySegment out, int cap) {
        try {
            String packetName = string(name, nameLen);
            byte[] bytes = new byte[len];
            MemorySegment.copy(data.reinterpret(len), 0, MemorySegment.ofArray(bytes), 0, len);
            org.bukkit.entity.Player target =
                    server != null ? server.api.getPlayer(new UUID(hi, lo)) : null;
            byte[] result = ProtocolBridge.clientbound(target, packetName, bytes);
            if (result == null) {
                return -1;
            }
            if (result.length > cap) {
                return -2;
            }
            MemorySegment.copy(MemorySegment.ofArray(result), 0, out.reinterpret(cap), 0,
                    result.length);
            return result.length == bytes.length && java.util.Arrays.equals(result, bytes) ? 0
                    : result.length;
        } catch (Throwable broken) {
            Logger.getLogger("Chunkwake").log(Level.WARNING, "clientbound packet bridge failed", broken);
            return 0;
        }
    }

    /** `/jfr start`: 1 — запись пошла, 0 — JFR недоступен или уже запущен. */
    static int jfrStart() {
        try {
            return JfrRecorder.start() ? 1 : 0;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.WARNING, "JFR start failed", t);
            return 0;
        }
    }

    /**
     * `/jfr stop`: длина пути к файлу в {@code out}, -1 — запись не идёт,
     * -2 — ошибка остановки или слишком маленький буфер.
     */
    static int jfrStop(MemorySegment out, int cap) {
        try {
            String path = JfrRecorder.stop();
            if (path == null) {
                return -1;
            }
            byte[] bytes = path.getBytes(StandardCharsets.UTF_8);
            if (bytes.length > cap) {
                return -2;
            }
            out.reinterpret(cap).copyFrom(MemorySegment.ofArray(bytes));
            return bytes.length;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.WARNING, "JFR stop failed", t);
            return -2;
        }
    }

    static void join(long hi, long lo, MemorySegment name, int len) {
        try {
            server.join(new UUID(hi, lo), string(name, len));
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "join failed", t);
        }
    }

    static void quit(long hi, long lo) {
        try {
            server.quit(new UUID(hi, lo));
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "quit failed", t);
        }
    }

    static int blockBreak(long hi, long lo, int x, int y, int z, MemorySegment key, int len) {
        try {
            return server.blockBreak(new UUID(hi, lo), x, y, z, string(key, len)) ? 1 : 0;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "block break failed", t);
            return 0;
        }
    }

    static int command(long hi, long lo, MemorySegment line, int len) {
        try {
            return server.command(new UUID(hi, lo), string(line, len)) ? 1 : 0;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "command failed", t);
            return 1;
        }
    }

    /** Событие с ответом: текст ответа в {@code out}; длина или -1 (без ответа). */
    static int event(int kind, long hi, long lo, MemorySegment arg, int len, MemorySegment out, int cap) {
        try {
            String reply = server.event(kind, new UUID(hi, lo), string(arg, len));
            byte[] b = reply.getBytes(StandardCharsets.UTF_8);
            if (b.length > cap) {
                return -1;
            }
            out.reinterpret(cap).copyFrom(MemorySegment.ofArray(b));
            return b.length;
        } catch (Throwable t) {
            Logger.getLogger("Chunkwake").log(Level.SEVERE, "event " + kind + " failed", t);
            return -1;
        }
    }

    // --- downcalls ---

    /** Снимок игрока (формат {@code Live::render}); {@code null} — не онлайн. */
    static String playerState(UUID id) {
        Scratch s = SCRATCH.get();
        if (s.busy) {
            s = new Scratch();
        }
        s.busy = true;
        try {
            while (true) {
                int cap = (int) s.out.byteSize();
                int n = (int) Hot.PLAYER_STATE.invokeExact(id.getMostSignificantBits(),
                        id.getLeastSignificantBits(), s.out, cap);
                if (n < 0) {
                    return null;
                }
                if (n <= cap) {
                    return string(s.out, n);
                }
                // Rust вернул длину больше ёмкости: инвентарь с тяжёлым NBT.
                s.out = Arena.ofAuto().allocate(n);
            }
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        } finally {
            if (s.out.byteSize() > SCRATCH_KEEP) {
                s.out = Arena.ofAuto().allocate(SCRATCH_OUT);
            }
            s.busy = false;
        }
    }

    /**
     * Отпечаток состояния игрока; {@code -1} — не онлайн.
     *
     * Дешёвый вызов: {@code PlayerImpl} сверяет его и переразбирает снимок
     * только при изменении, а не на каждый {@code getHealth()}.
     */
    static long playerVersion(UUID id) {
        try {
            return (long) Hot.PLAYER_VERSION.invokeExact(id.getMostSignificantBits(),
                    id.getLeastSignificantBits());
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    /** Ответы вместо ядра в тестах; на сервере {@code Hot.WORLD} есть всегда. */
    static java.util.function.UnaryOperator<String> offline;

    /** Запрос к миру: {@code get x y z} → имя блока, {@code set x y z имя} → {@code 1}/{@code 0}. */
    static String world(String line) {
        if (Hot.WORLD == null && offline != null) {
            return offline.apply(line);
        }
        Scratch s = SCRATCH.get();
        if (s.busy) {
            // Вложенный запрос (пакет ProtocolLib изнутри запроса): строка
            // внешнего ещё читается из общего буфера, пишем в свой.
            s = new Scratch();
        }
        s.busy = true;
        try {
            byte[] b = line.getBytes(StandardCharsets.UTF_8);
            if (b.length > s.in.byteSize()) {
                s.in = Arena.ofAuto().allocate(b.length * 2L);
            }
            MemorySegment.copy(b, 0, s.in, java.lang.foreign.ValueLayout.JAVA_BYTE, 0, b.length);
            int n = (int) Hot.WORLD.invokeExact(s.in, b.length, s.out, (int) s.out.byteSize());
            if (n < 0) {
                s.out = Arena.ofAuto().allocate(-(long) n);
                MemorySegment.copy(WORLD_REST, 0, s.in, java.lang.foreign.ValueLayout.JAVA_BYTE, 0, WORLD_REST.length);
                n = (int) Hot.WORLD.invokeExact(s.in, WORLD_REST.length, s.out, (int) s.out.byteSize());
            }
            byte[] reply = new byte[Math.max(n, 0)];
            MemorySegment.copy(s.out, java.lang.foreign.ValueLayout.JAVA_BYTE, 0, reply, 0, reply.length);
            if (s.out.byteSize() > SCRATCH_KEEP) {
                s.out = Arena.ofAuto().allocate(SCRATCH_OUT);
            }
            return new String(reply, StandardCharsets.UTF_8);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        } finally {
            s.busy = false;
        }
    }

    /** Остаток ответа, который не влез в буфер прошлого вызова ({@code WORLD_REST} в Rust). */
    private static final byte[] WORLD_REST = "\0rest".getBytes(StandardCharsets.UTF_8);
    private static final int SCRATCH_OUT = 8192;
    /** Буфер больше этого не держим: редкий снимок чанка не должен жить в потоке. */
    private static final int SCRATCH_KEEP = 256 << 10;

    /**
     * Буферы запроса мира на поток. Самый частый вызов плагинов: своя
     * арена и обнуление 8 КиБ на каждый {@code getBlock} стоили дороже ответа.
     */
    private static final class Scratch {
        MemorySegment in = Arena.ofAuto().allocate(1024);
        MemorySegment out = Arena.ofAuto().allocate(SCRATCH_OUT);
        boolean busy;
    }

    private static final ThreadLocal<Scratch> SCRATCH = ThreadLocal.withInitial(Scratch::new);

    /** Перечитать `whitelist.json` и файлы банов после правки из плагина. */
    static void reloadAccess() {
        if (world == null) {
            return; // Java-тесты без запущенного Rust.
        }
        world("@" + WorldImpl.OVERWORLD + " access reload");
    }

    /** Большой ответ мира (hex-снимок чанка): байты без UTF-8 перекодирования. */
    static byte[] worldBytes(String line, int cap) {
        try (Arena a = Arena.ofConfined()) {
            byte[] b = line.getBytes(StandardCharsets.UTF_8);
            MemorySegment out = a.allocate(cap);
            int n = (int) world.invokeExact(a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, b), b.length,
                    out, cap);
            if (n < 0) {
                out = a.allocate(-(long) n);
                n = (int) world.invokeExact(a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, WORLD_REST),
                        WORLD_REST.length, out, (int) out.byteSize());
            }
            if (n <= 0) {
                return new byte[0];
            }
            return out.asSlice(0, n).toArray(java.lang.foreign.ValueLayout.JAVA_BYTE);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    /** Сырой пакет игроку (NMS-мост: DecentHolograms/TAB). */
    static boolean sendPacket(UUID id, byte[] data) {
        if (data == null || data.length == 0) {
            return false;
        }
        try (Arena a = Arena.ofConfined()) {
            return (int) sendPacket.invokeExact(id.getMostSignificantBits(),
                    id.getLeastSignificantBits(),
                    a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, data),
                    data.length) != 0;
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    static boolean playerControl(UUID id, String line) {
        try (Arena a = Arena.ofConfined()) {
            byte[] b = line.getBytes(StandardCharsets.UTF_8);
            return (int) playerControl.invokeExact(id.getMostSignificantBits(), id.getLeastSignificantBits(),
                    a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, b), b.length) != 0;
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    /** Уровень оператора из {@code ops.json} (0 — не оператор). */
    static int opLevel(UUID id) {
        try {
            return (int) opLevel.invokeExact(id.getMostSignificantBits(), id.getLeastSignificantBits());
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    static void setOp(UUID id, boolean op) {
        try {
            setOp.invokeExact(id.getMostSignificantBits(), id.getLeastSignificantBits(), op ? 1 : 0);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    static void sendMessage(UUID to, String json) {
        try (Arena a = Arena.ofConfined()) {
            byte[] b = json.getBytes(StandardCharsets.UTF_8);
            sendMessage.invokeExact(to.getMostSignificantBits(), to.getLeastSignificantBits(),
                    a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, b), b.length);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    static void broadcast(String json) {
        callText(broadcast, json);
    }

    static void setCommands(String names) {
        callText(setCommands, names);
    }

    static void log(int level, String message) {
        try (Arena a = Arena.ofConfined()) {
            byte[] b = message.getBytes(StandardCharsets.UTF_8);
            log.invokeExact(level, a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, b), b.length);
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    private static void callText(MethodHandle h, String text) {
        try (Arena a = Arena.ofConfined()) {
            byte[] b = text.getBytes(StandardCharsets.UTF_8);
            h.invokeExact(a.allocateFrom(java.lang.foreign.ValueLayout.JAVA_BYTE, b), b.length);
        } catch (Throwable t) {
            throw new IllegalStateException(t);
        }
    }

    /** Флаги в общей памяти (Rust читает их атомарно). */
    static void setFlag(int slot, long value) {
        if (table == null) {
            return; // тесты без Rust-сервера
        }
        table.setAtIndex(JAVA_LONG, slot, value);
    }

    static String string(MemorySegment ptr, int len) {
        return new String(ptr.reinterpret(len).toArray(java.lang.foreign.ValueLayout.JAVA_BYTE),
                StandardCharsets.UTF_8);
    }
}
