package net.minecraft.server.players;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.minecraft.server.level.ServerPlayer;
import org.bukkit.Bukkit;
import org.bukkit.craftbukkit.entity.CraftPlayer;
import org.bukkit.entity.Player;

/** NMS {@code PlayerList}: игроки сервера глазами кода Minecraft. */
public class PlayerList {
    /** {@code PlayerList.getPlayers()}: все, кто сейчас на сервере. */
    public List<ServerPlayer> getPlayers() {
        return handles(Bukkit.getOnlinePlayers());
    }

    /** {@code ServerPlayer} каждого из {@code players}. */
    public static List<ServerPlayer> handles(Iterable<? extends Player> players) {
        List<ServerPlayer> out = new ArrayList<>();
        for (Player player : players) {
            if (player instanceof CraftPlayer craft) {
                out.add(craft.getHandle());
            }
        }
        return out;
    }

    public ServerPlayer getPlayer(UUID id) {
        return Bukkit.getPlayer(id) instanceof CraftPlayer craft ? craft.getHandle() : null;
    }

    public ServerPlayer getPlayerByName(String name) {
        return Bukkit.getPlayerExact(name) instanceof CraftPlayer craft ? craft.getHandle() : null;
    }

    public int getPlayerCount() {
        return Bukkit.getOnlinePlayers().size();
    }

    public int getMaxPlayers() {
        return Bukkit.getMaxPlayers();
    }

    public boolean isOp(NameAndId user) {
        return Bukkit.getOfflinePlayer(user.id()).isOp();
    }

    /** {@code PlayerList.reloadResources()} (CraftEngine). */
    public void reloadResources() {
    }

    /** {@code PlayerList.reloadRecipeData()} (CraftEngine). */
    public void reloadRecipeData() {
    }
}
