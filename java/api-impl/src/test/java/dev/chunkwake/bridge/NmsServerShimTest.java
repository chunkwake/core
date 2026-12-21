package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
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

    @Test
    void voicechatLegacyChatSignatureIsFound() throws Exception {
        assertTrue(net.minecraft.network.chat.IChatBaseComponent.class
                .isAssignableFrom(net.minecraft.network.chat.Component.class));
        var method = net.minecraft.server.level.ServerPlayer.class.getDeclaredMethod(
                "sendSystemMessage",
                net.minecraft.network.chat.IChatBaseComponent.class, boolean.class);
        method.invoke(new net.minecraft.server.level.ServerPlayer(),
                net.minecraft.network.chat.Component.literal("probe"), false);
    }

    @Test
    void updateFolderFileIsNeverNull() {
        CraftServer craft = new CraftServer(new Object());
        assertEquals("update", craft.getUpdateFolder());
        java.io.File folder = craft.getUpdateFolderFile();
        assertNotNull(folder);
        assertEquals("update", folder.getName());
        assertEquals("plugins", folder.getParentFile().getName());
    }
}
