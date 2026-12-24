package org.bukkit.craftbukkit.entity;

import dev.chunkwake.bridge.PlayerCalls;
import net.minecraft.server.level.ServerPlayer;

/**
 * CraftBukkit-совместимый класс игрока: наследник {@link CraftHumanEntity}
 * с {@code getHandle()}, который ищут DecentHolograms, TAB и другие плагины.
 */
public class CraftPlayer extends CraftHumanEntity {
    private final ServerPlayer fallback;

    public CraftPlayer(Object impl) {
        super(impl);
        this.fallback = new ServerPlayer();
    }

    /** CraftPlayer с настоящей identity игрока (UUID + имя). */
    public CraftPlayer(Object impl, java.util.UUID id, String name) {
        super(impl);
        this.fallback = new ServerPlayer(id, name);
    }

    /** Привязывает NMS-соединение к игроку (NMS-мост плагинов). */
    public void bindConnection(java.util.UUID owner) {
        this.fallback.connection.connection.setOwner(owner);
    }

    /** Конструктор как у CraftBukkit: `CraftPlayer(CraftServer, ServerPlayer)`. */
    public CraftPlayer(org.bukkit.craftbukkit.CraftServer server, ServerPlayer entity) {
        super(server, entity);
        this.fallback = entity == null ? new ServerPlayer() : entity;
    }

    /** Как в CraftBukkit: игрок равен себе после перезахода и своему `OfflinePlayer`. */
    @Override
    public boolean equals(Object o) {
        return o == this || o instanceof org.bukkit.OfflinePlayer other
                && getUniqueId() != null && getUniqueId().equals(other.getUniqueId());
    }

    @Override
    public int hashCode() {
        java.util.UUID id = getUniqueId();
        return id == null ? System.identityHashCode(this) : 485 + id.hashCode();
    }

    public ServerPlayer getHandle() {
        return this.entity != null ? this.entity : this.fallback;
    }

    /**
     * Как {@code CraftPlayer.refreshPlayer}: переслать клиентам обновлённый
     * профиль. Метод проверяют плагины (SkinsRestorer) через рефлексию, чтобы
     * выбрать современный Paper-путь смены скина через {@link #setPlayerProfile}.
     */
    public void refreshPlayer() {
    }

    /** CraftBukkit-методы каналов, которые ищет Simple Voice Chat. */
    public void addChannel(String channel) {
        PlayerCalls.extra(getHandle(), "addChannel", channel);
    }

    public void removeChannel(String channel) {
        PlayerCalls.extra(getHandle(), "removeChannel", channel);
    }
}
