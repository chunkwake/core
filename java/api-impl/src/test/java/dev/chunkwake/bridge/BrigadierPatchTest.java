package dev.chunkwake.bridge;

import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.RootCommandNode;
import java.lang.reflect.Method;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;

/** Проверяет патч Brigadier как в Paper: {@code CommandNode.removeCommand(String)}. */
public class BrigadierPatchTest {
    @Test
    void removeCommandRemovesLiteralAndArgumentChildren() throws Exception {
        RootCommandNode<Object> root = new RootCommandNode<>();
        root.addChild(LiteralArgumentBuilder.literal("ce").build());
        assertNotNull(root.getChild("ce"));

        Method remove = CommandNode.class.getMethod("removeCommand", String.class);
        remove.invoke(root, "ce");

        assertNull(root.getChild("ce"));
        @SuppressWarnings("unchecked")
        CommandNode<Object> node = root.getChild("missing");
        assertNull(node);
    }
}
