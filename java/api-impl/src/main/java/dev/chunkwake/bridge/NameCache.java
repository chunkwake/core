package dev.chunkwake.bridge;

import java.util.Optional;
import java.util.UUID;
import net.minecraft.server.players.NameAndId;
import net.minecraft.server.players.UserNameToIdResolver;
import org.bukkit.Bukkit;
import org.bukkit.OfflinePlayer;

/** NMS-кэш «имя — UUID» поверх тех, кого сервер уже видел. */
public final class NameCache implements UserNameToIdResolver {
    public static final NameCache INSTANCE = new NameCache();

    private NameCache() {
    }

    @Override
    public Optional<NameAndId> get(String name) {
        return known(Bukkit.getOfflinePlayerIfCached(name));
    }

    @Override
    public Optional<NameAndId> get(UUID id) {
        return known(Bukkit.getOfflinePlayer(id));
    }

    private static Optional<NameAndId> known(OfflinePlayer player) {
        return player == null || player.getName() == null ? Optional.empty()
                : Optional.of(new NameAndId(player.getUniqueId(), player.getName()));
    }

    @Override
    public void add(NameAndId user) {
    }

    @Override
    public void resolveOfflineUsers(boolean value) {
    }

    @Override
    public void save() {
    }
}
