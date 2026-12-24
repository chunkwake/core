package net.minecraft.server.permissions;

/** NMS {@code LevelBasedPermissionSet}: права по уровню оператора. */
public interface LevelBasedPermissionSet extends PermissionSet {
    LevelBasedPermissionSet ALL = () -> PermissionLevel.ALL;
    LevelBasedPermissionSet MODERATOR = () -> PermissionLevel.MODERATORS;
    LevelBasedPermissionSet GAMEMASTER = () -> PermissionLevel.GAMEMASTERS;
    LevelBasedPermissionSet ADMIN = () -> PermissionLevel.ADMINS;
    LevelBasedPermissionSet OWNER = () -> PermissionLevel.OWNERS;

    PermissionLevel level();

    @Override
    default boolean hasPermission(Permission permission) {
        return permission instanceof Permission.HasCommandLevel check
                && this.level().isEqualOrHigherThan(check.level());
    }

    static LevelBasedPermissionSet forLevel(PermissionLevel level) {
        return switch (level) {
            case ALL -> ALL;
            case MODERATORS -> MODERATOR;
            case GAMEMASTERS -> GAMEMASTER;
            case ADMINS -> ADMIN;
            case OWNERS -> OWNER;
        };
    }
}
