package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.dedicated.DedicatedServer;
import org.bukkit.craftbukkit.CraftServer;
import org.junit.jupiter.api.Test;

/** Шимы NMS-сервера, которые ищут Veinminer и Simple Voice Chat. */
final class NmsServerShimTest {
    @Test
    void staticAndCraftServerHandlesAreStable() {
        MinecraftServer first = MinecraftServer.getServer();
        assertNotNull(first);
        assertSame(first, MinecraftServer.getServer());
        assertTrue(first instanceof DedicatedServer);

        CraftServer craft = new CraftServer(new Object());
        assertNotNull(craft.getServer());
        assertTrue(craft.getServer() instanceof DedicatedServer);
    }
}
