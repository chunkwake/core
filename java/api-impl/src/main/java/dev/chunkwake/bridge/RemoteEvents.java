package dev.chunkwake.bridge;

import com.destroystokyo.paper.event.server.GS4QueryEvent;
import com.destroystokyo.paper.event.server.GS4QueryEvent.QueryResponse;
import com.destroystokyo.paper.event.server.GS4QueryEvent.QueryResponse.PluginInformation;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.command.RemoteConsoleCommandSender;
import org.bukkit.event.server.RemoteServerCommandEvent;
import org.bukkit.plugin.Plugin;

/** RCON и опрос GameSpy4: номера 440–442 {@code live::Event}. */
final class RemoteEvents {
    private RemoteEvents() {}

    /** {@code CraftRemoteConsoleCommandSender}: права консоли, ответы копятся для клиента. */
    static final class Remote extends ChunkwakeServer.Console {
        private final StringBuilder output = new StringBuilder();
        private final SocketAddress address;

        Remote(ChunkwakeServer server, SocketAddress address) {
            super(server);
            this.address = address;
        }

        public SocketAddress getAddress() { return address; }
        @Override public String getName() { return "Rcon"; }
        @Override public Component name() { return Component.text("Rcon"); }

        /** Плагин может ответить и из своего потока. */
        @Override
        public void sendMessage(String m) {
            synchronized (output) {
                output.append(m).append('\n');
            }
        }

        @Override public void sendMessage(Component c) { sendMessage(ChunkwakeServer.plain(c)); }

        public void setOp(boolean value) {
            throw new UnsupportedOperationException("Cannot change operator status of remote controller.");
        }

        String output() {
            synchronized (output) {
                return output.toString();
            }
        }
    }

    private static Remote remote(EventTable.Ctx c) {
        return new Remote(c.server, new InetSocketAddress(c.f(0), c.i(1)));
    }

    private static RemoteConsoleCommandSender sender(Remote remote) {
        return Stub.of(RemoteConsoleCommandSender.class, remote);
    }

    static void register() {
        EventTable.on(440, c -> {
            String line = c.line(1);
            var e = new RemoteServerCommandEvent(sender(remote(c)), line);
            if (c.call(e)) {
                return "c";
            }
            return e.getCommand().equals(line) ? "" : "m " + e.getCommand();
        }, RemoteServerCommandEvent.getHandlerList());
        EventTable.on(441, c -> {
            Remote remote = remote(c);
            return c.server.dispatchCommand(sender(remote), c.line(1)) ? "1" + remote.output() : "0";
        });
        EventTable.on(442, RemoteEvents::query);
    }

    /** Поля — как в {@code QueryStatus::lines}. */
    private static String query(EventTable.Ctx c) {
        var api = c.server.api;
        var plugins = new ArrayList<PluginInformation>();
        for (Plugin plugin : api.getPluginManager().getPlugins()) {
            plugins.add(PluginInformation.of(plugin.getName(), plugin.getPluginMeta().getVersion()));
        }
        String players = c.line(5);
        var response = QueryResponse.builder()
                .motd(c.line(1)).gameVersion(c.line(2)).map(c.line(3)).hostname(c.line(4))
                .currentPlayers(c.i(2)).maxPlayers(c.i(3)).port(c.i(4))
                .players(players.isEmpty() ? List.of() : List.of(players.split(" ")))
                .serverVersion(api.getName() + " on " + api.getBukkitVersion())
                .plugins(plugins)
                .build();
        if (GS4QueryEvent.getHandlerList().getRegisteredListeners().length > 0) {
            var type = c.f(0).equals("FULL") ? GS4QueryEvent.QueryType.FULL : GS4QueryEvent.QueryType.BASIC;
            var e = new GS4QueryEvent(type, new InetSocketAddress(c.f(1), 0).getAddress(), response);
            c.call(e);
            response = e.getResponse();
        }
        var list = new StringBuilder(response.getServerVersion());
        String separator = ": ";
        for (PluginInformation plugin : response.getPlugins()) {
            list.append(separator).append(plugin.getName());
            if (plugin.getVersion() != null) {
                list.append(' ').append(plugin.getVersion().replace(";", ","));
            }
            separator = "; ";
        }
        return String.join("\n", response.getCurrentPlayers() + " " + response.getMaxPlayers() + " " + response.getPort(),
                one(response.getMotd()), one(response.getGameVersion()), one(response.getMap()),
                one(response.getHostname()), one(String.join(" ", response.getPlayers())), one(list.toString()));
    }

    private static String one(String text) {
        return text.replace('\n', ' ');
    }
}
