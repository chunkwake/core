package dev.chunkwake.bridge;

import com.destroystokyo.paper.ClientOption;
import com.destroystokyo.paper.SkinParts;
import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import io.papermc.paper.connection.PlayerConfigurationConnection;
import io.papermc.paper.connection.PlayerGameConnection;
import io.papermc.paper.dialog.DialogResponseView;
import io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent;
import io.papermc.paper.event.connection.configuration.PlayerCodeOfConductSendEvent;
import io.papermc.paper.event.connection.configuration.PlayerConnectionInitialConfigureEvent;
import io.papermc.paper.event.connection.configuration.PlayerConnectionReconfigureEvent;
import io.papermc.paper.event.player.PlayerCustomClickEvent;
import java.io.ByteArrayOutputStream;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.nio.charset.StandardCharsets;
import java.util.HexFormat;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.dialog.DialogLike;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.nbt.api.BinaryTagHolder;
import net.kyori.adventure.resource.ResourcePackInfo;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.NamespacedKey;
import org.bukkit.event.player.PlayerLinksSendEvent;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.messaging.StandardMessenger;

/**
 * Фаза configuration: номера 460–468 {@code live::Event} и
 * {@code PlayerConfigurationConnection} поверх команд {@code config <uuid> …}.
 */
final class ConfigurationEvents {
    private ConfigurationEvents() {}

    private static final Map<UUID, Connection> CONNECTIONS = new ConcurrentHashMap<>();
    private static final GsonComponentSerializer GSON = GsonComponentSerializer.gson();

    /** Тело пакета, которое ядро шлёт как есть. */
    static final class Body {
        private final ByteArrayOutputStream out = new ByteArrayOutputStream();

        Body bool(boolean v) {
            out.write(v ? 1 : 0);
            return this;
        }

        Body varInt(int v) {
            while ((v & ~0x7f) != 0) {
                out.write(v & 0x7f | 0x80);
                v >>>= 7;
            }
            out.write(v);
            return this;
        }

        Body bytes(byte[] v) {
            out.writeBytes(v);
            return this;
        }

        Body string(String v) {
            byte[] utf = v.getBytes(StandardCharsets.UTF_8);
            return varInt(utf.length).bytes(utf);
        }

        Body uuid(UUID id) {
            for (long half : new long[] {id.getMostSignificantBits(), id.getLeastSignificantBits()}) {
                for (int shift = 56; shift >= 0; shift -= 8) {
                    out.write((int) (half >>> shift));
                }
            }
            return this;
        }

        String hex() {
            return HexFormat.of().formatHex(out.toByteArray());
        }
    }

    /** Соединение в фазе configuration. */
    static final class Connection implements PlayerConfigurationConnection {
        final ChunkwakeServer server;
        final UUID id;
        private volatile String[] head = new String[0];
        private volatile String brand = "";
        private volatile String properties = "";
        private volatile boolean connected = true;
        private final Map<String, CompletableFuture<byte[]>> cookies = new ConcurrentHashMap<>();
        private final PackCallbacks packs = new PackCallbacks();

        Connection(ChunkwakeServer server, UUID id) {
            this.server = server;
            this.id = id;
        }

        /** Строки {@code phase::head}. */
        void update(String first, String brand, String properties) {
            this.head = first.split(" ");
            this.brand = brand;
            this.properties = properties;
        }

        private String field(int i, String other) {
            String[] h = head;
            return i < h.length && !h[i].equals("-") ? h[i] : other;
        }

        private int number(int i, int other) {
            return Integer.parseInt(field(i, Integer.toString(other)));
        }

        private boolean command(String line) {
            return connected && "1".equals(Bridge.world("config " + id + " " + line));
        }

        private void send(String packet, Body body) {
            command("send " + packet + " " + body.hex());
        }

        @Override
        public void disconnect(Component reason) {
            command("disconnect " + GSON.serialize(reason));
            connected = false;
        }

        @Override public boolean isConnected() { return connected; }
        @Override public boolean isTransferred() { return number(5, 0) == 1; }
        @Override public SocketAddress getAddress() { return getClientAddress(); }

        @Override
        public InetSocketAddress getClientAddress() {
            return new InetSocketAddress(field(1, "127.0.0.1"), number(2, 0));
        }

        @Override
        public InetSocketAddress getVirtualHost() {
            return InetSocketAddress.createUnresolved(field(3, "localhost"), number(4, 25565));
        }

        @Override public InetSocketAddress getHAProxyAddress() { return null; }

        @Override
        public void sendReportDetails(Map<String, String> details) {
            Body body = new Body().varInt(details.size());
            details.forEach((k, v) -> body.string(k).string(v));
            send("custom_report_details", body);
        }

        @Override
        public void sendLinks(org.bukkit.ServerLinks links) {
            command("links " + Links.lines(links.getLinks()));
        }

        @Override
        public void transfer(String host, int port) {
            // Третье поле — свойства для нового сервера, пустая карта.
            send("transfer", new Body().string(host).varInt(port).varInt(0));
        }

        @Override
        @SuppressWarnings("unchecked")
        public <T> T getClientOption(ClientOption<T> option) {
            Object value;
            if (option == ClientOption.LOCALE) {
                value = field(6, "en_us");
            } else if (option == ClientOption.VIEW_DISTANCE) {
                value = number(7, 2);
            } else if (option == ClientOption.SKIN_PARTS) {
                value = skin(number(8, 0));
            } else if (option == ClientOption.MAIN_HAND) {
                value = number(9, 1) == 0 ? org.bukkit.inventory.MainHand.LEFT
                        : org.bukkit.inventory.MainHand.RIGHT;
            } else if (option == ClientOption.TEXT_FILTERING_ENABLED) {
                value = number(10, 0) == 1;
            } else if (option == ClientOption.ALLOW_SERVER_LISTINGS) {
                value = number(11, 0) == 1;
            } else if (option == ClientOption.CHAT_COLORS_ENABLED) {
                value = true;
            } else if (option == ClientOption.CHAT_VISIBILITY) {
                value = ClientOption.ChatVisibility.FULL;
            } else if (option == ClientOption.PARTICLE_VISIBILITY) {
                value = ClientOption.ParticleVisibility.ALL;
            } else {
                throw new IllegalStateException("unknown client option");
            }
            return (T) value;
        }

        private static SkinParts skin(int raw) {
            return Stub.of(SkinParts.class, new Object() {
                public boolean hasCapeEnabled() { return (raw & 1) != 0; }
                public boolean hasJacketEnabled() { return (raw & 2) != 0; }
                public boolean hasLeftSleeveEnabled() { return (raw & 4) != 0; }
                public boolean hasRightSleeveEnabled() { return (raw & 8) != 0; }
                public boolean hasLeftPantsEnabled() { return (raw & 16) != 0; }
                public boolean hasRightPantsEnabled() { return (raw & 32) != 0; }
                public boolean hasHatsEnabled() { return (raw & 64) != 0; }
                public int getRaw() { return raw; }
            });
        }

        @Override public String getClientBrandName() { return brand.isEmpty() ? null : brand; }

        @Override
        public void storeCookie(NamespacedKey key, byte[] value) {
            if (value.length > 5120) {
                throw new IllegalArgumentException("Cookie value too large, must be smaller than 5120 bytes");
            }
            send("store_cookie", new Body().string(key.toString()).varInt(value.length).bytes(value));
        }

        @Override
        public CompletableFuture<byte[]> retrieveCookie(NamespacedKey key) {
            CompletableFuture<byte[]> reply =
                    cookies.computeIfAbsent(key.toString(), k -> new CompletableFuture<>());
            send("cookie_request", new Body().string(key.toString()));
            return reply;
        }

        @Override
        public void sendPluginMessage(Plugin source, String channel, byte[] message) {
            StandardMessenger.validatePluginMessage(server.api.getMessenger(), source, channel, message);
            send("custom_payload", new Body().string(channel).bytes(message));
        }

        @Override public Set<String> getListeningPluginChannels() { return Set.of(); }

        @Override
        public PlayerProfile getProfile() {
            ProfileImpl profile = new ProfileImpl(id, field(0, ""));
            for (String line : properties.split("\t")) {
                String[] f = line.split(" ", -1);
                if (f.length >= 2) {
                    profile.setProperty(new ProfileProperty(f[0], f[1],
                            f.length > 2 && !f[2].isEmpty() ? f[2] : null));
                }
            }
            return profile;
        }

        @Override public void clearChat() { send("reset_chat", new Body()); }
        @Override public void completeReconfiguration() { command("complete"); }

        /** Что клиент умеет до входа в мир: диалоги и ресурс-паки. */
        @Override
        public Audience getAudience() {
            return new Audience() {
                @Override
                public void showDialog(DialogLike dialog) {
                    command("dialog " + Dialogs.spec(dialog));
                }

                @Override
                public void closeDialog() {
                    send("clear_dialog", new Body());
                }

                @Override
                public void sendResourcePacks(ResourcePackRequest request) {
                    if (request.replace()) {
                        clearResourcePacks();
                    }
                    packs.expect(request);
                    for (ResourcePackInfo pack : request.packs()) {
                        Component prompt = request.prompt();
                        Body body = new Body().uuid(pack.id()).string(pack.uri().toString())
                                .string(pack.hash()).bool(request.required()).bool(prompt != null);
                        if (prompt != null) {
                            // Компонент пакета — NBT; строковый тег клиент принимает.
                            byte[] text = net.kyori.adventure.text.serializer.plain
                                    .PlainTextComponentSerializer.plainText().serialize(prompt)
                                    .getBytes(StandardCharsets.UTF_8);
                            body.bytes(new byte[] {8, (byte) (text.length >> 8), (byte) text.length}).bytes(text);
                        }
                        send("resource_pack_push", body);
                    }
                }

                @Override
                public void removeResourcePacks(UUID pack, UUID... others) {
                    send("resource_pack_pop", new Body().bool(true).uuid(pack));
                    for (UUID other : others) {
                        send("resource_pack_pop", new Body().bool(true).uuid(other));
                    }
                }

                @Override
                public void clearResourcePacks() {
                    send("resource_pack_pop", new Body().bool(false));
                }
            };
        }

        void pack(String line) {
            String[] f = line.split(" ");
            packs.received(UUID.fromString(f[0]), Integer.parseInt(f[1]), getAudience());
        }

        void cookie(String key, String hex) {
            CompletableFuture<byte[]> reply = cookies.remove(key);
            if (reply != null) {
                reply.complete(hex.equals("-") ? null : HexFormat.of().parseHex(hex));
            }
        }

        void closed() {
            connected = false;
            cookies.values().forEach(f -> f.complete(null));
            cookies.clear();
        }
    }

    /** Адрес из рукопожатия, если соединение доходило до событий настройки. */
    static InetSocketAddress virtualHost(UUID id) {
        Connection connection = CONNECTIONS.get(id);
        return connection == null ? null : connection.getVirtualHost();
    }

    private static Connection connection(EventTable.Ctx c) {
        Connection connection = CONNECTIONS.computeIfAbsent(c.id, id -> new Connection(c.server, id));
        connection.update(c.line(0), c.line(1), c.line(2));
        return connection;
    }

    /** Всё с {@code from}-й строки: своя часть аргумента. */
    private static String tail(EventTable.Ctx c, int from) {
        var out = new StringBuilder();
        for (int i = from; i < c.lines(); i++) {
            out.append(i > from ? "\n" : "").append(c.line(i));
        }
        return out.toString();
    }

    /** {@code DialogResponseViewImpl} поверх SNBT ответа. */
    private static DialogResponseView response(String snbt) {
        Map<String, String> fields = Snbt.fields(snbt);
        return new DialogResponseView() {
            @Override public BinaryTagHolder payload() { return BinaryTagHolder.binaryTagHolder(snbt); }
            @Override public String getText(String key) { return Snbt.text(fields.get(key)); }

            @Override
            public Boolean getBoolean(String key) {
                Float v = getFloat(key);
                return v == null ? null : v != 0;
            }

            @Override public Float getFloat(String key) { return Snbt.number(fields.get(key)); }
        };
    }

    private static final class Click extends PlayerCustomClickEvent {
        private final String payload;

        Click(Key key, Connection connection, String payload) {
            super(key, connection);
            this.payload = payload;
        }

        @Override
        public BinaryTagHolder getTag() {
            return payload.isEmpty() ? null : BinaryTagHolder.binaryTagHolder(payload);
        }

        @Override
        public DialogResponseView getDialogResponseView() {
            return payload.isEmpty() ? null : response(payload);
        }
    }

    /** {@code PlayerGameConnection} игрока в мире: делегирует самому игроку. */
    static PlayerGameConnection game(ChunkwakeServer server, PlayerImpl impl) {
        org.bukkit.entity.Player player = impl.api;
        return Stub.of(PlayerGameConnection.class, new Object() {
            public org.bukkit.entity.Player getPlayer() { return player; }
            public void reenterConfiguration() { Bridge.world("config " + impl.id + " reconfigure"); }
            public void disconnect(Component reason) { player.kick(reason); }
            public boolean isConnected() { return impl.online; }
            public boolean isTransferred() { return player.isTransferred(); }
            public SocketAddress getAddress() { return player.getAddress(); }
            public InetSocketAddress getClientAddress() { return player.getAddress(); }
            public InetSocketAddress getVirtualHost() { return player.getVirtualHost(); }
            public InetSocketAddress getHAProxyAddress() { return null; }
            public void sendLinks(org.bukkit.ServerLinks links) { impl.sendLinks(links); }
            public void transfer(String host, int port) { player.transfer(host, port); }
            public Object getClientOption(ClientOption<?> option) { return player.getClientOption(option); }
            public String getClientBrandName() { return player.getClientBrandName(); }
            public void storeCookie(NamespacedKey key, byte[] value) { player.storeCookie(key, value); }
            public CompletableFuture<byte[]> retrieveCookie(NamespacedKey key) { return player.retrieveCookie(key); }
            public void sendPluginMessage(Plugin source, String channel, byte[] message) {
                player.sendPluginMessage(source, channel, message);
            }
            public Set<String> getListeningPluginChannels() { return player.getListeningPluginChannels(); }
        });
    }

    static void register() {
        EventTable.on(460, c -> {
            c.call(new PlayerConnectionInitialConfigureEvent(connection(c)));
            return "";
        }, PlayerConnectionInitialConfigureEvent.getHandlerList());
        EventTable.on(461, c -> {
            c.call(new AsyncPlayerConnectionConfigureEvent(connection(c)));
            return "";
        }, AsyncPlayerConnectionConfigureEvent.getHandlerList());
        EventTable.on(462, c -> {
            String before = tail(c, 3);
            Links links = Links.local(before);
            c.call(new PlayerLinksSendEvent(connection(c), links));
            String after = links.lines();
            return after.equals(before) ? "" : "=" + after;
        }, PlayerLinksSendEvent.getHandlerList());
        EventTable.on(463, c -> {
            String before = tail(c, 3);
            var e = new PlayerCodeOfConductSendEvent(connection(c), before.isEmpty() ? null : before);
            c.call(e);
            String after = e.getCodeOfConduct() == null ? "" : e.getCodeOfConduct();
            return after.equals(before) ? "" : "=" + after;
        }, PlayerCodeOfConductSendEvent.getHandlerList());
        EventTable.on(464, c -> {
            c.call(new PlayerConnectionReconfigureEvent(connection(c)));
            return "";
        }, PlayerConnectionReconfigureEvent.getHandlerList());
        EventTable.on(465, c -> {
            c.call(new Click(Key.key(c.line(3)), connection(c), c.line(4)));
            return "";
        }, PlayerCustomClickEvent.getHandlerList());
        EventTable.on(466, c -> {
            connection(c).cookie(c.line(3), c.line(4));
            return "";
        });
        EventTable.on(468, c -> {
            connection(c).pack(c.line(3));
            return "";
        });
        EventTable.on(467, c -> {
            Connection gone = CONNECTIONS.remove(c.id);
            if (gone != null) {
                gone.closed();
            }
            return "";
        });
    }
}
