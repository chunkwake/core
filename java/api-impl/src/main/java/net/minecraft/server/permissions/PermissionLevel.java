package net.minecraft.server.permissions;

/** NMS {@code PermissionLevel}: уровни прав оператора. */
public enum PermissionLevel implements net.minecraft.util.StringRepresentable {
    ALL("all", 0),
    MODERATORS("moderators", 1),
    GAMEMASTERS("gamemasters", 2),
    ADMINS("admins", 3),
    OWNERS("owners", 4);

    private final String name;
    private final int id;

    PermissionLevel(String name, int id) {
        this.name = name;
        this.id = id;
    }

    public static PermissionLevel byId(int level) {
        return values()[Math.clamp(level, 0, values().length - 1)];
    }

    public int id() {
        return this.id;
    }

    public boolean isEqualOrHigherThan(PermissionLevel other) {
        return this.id >= other.id;
    }

    @Override
    public String getSerializedName() {
        return this.name;
    }
}
