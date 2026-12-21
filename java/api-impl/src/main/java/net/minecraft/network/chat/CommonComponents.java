package net.minecraft.network.chat;

/** NMS {@code CommonComponents} (LevelledMobs, CraftEngine). */
public final class CommonComponents {
    public static final Component EMPTY = Component.empty();
    public static final Component NEW_LINE = Component.literal("\n");
    public static final Component SPACE = Component.literal(" ");
    public static final Component OPTIONAL_SPACE = Component.literal(" ");

    private CommonComponents() {
    }
}
