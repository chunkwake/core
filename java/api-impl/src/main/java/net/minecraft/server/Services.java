package net.minecraft.server;

import net.minecraft.server.players.UserNameToIdResolver;

/** NMS {@code Services}: из служб Mojang плагинам нужен только поиск имён. */
public record Services(UserNameToIdResolver nameToIdCache) {
}
