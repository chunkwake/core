package net.minecraft.world.scores;

/** NMS {@code Team}: базовый класс команд (PlayerTeam должен его наследовать). */
public class Team {
    public enum Visibility {
        ALWAYS,
        NEVER,
        HIDE_FOR_OTHER_TEAMS,
        HIDE_FOR_OWN_TEAM
    }

    public enum CollisionRule {
        ALWAYS,
        NEVER,
        PUSH_OTHER_TEAMS,
        PUSH_OWN_TEAM
    }

    public Team() {
    }

    public boolean isAlliedTo(Team other) {
        return this == other;
    }

    public String getName() {
        return "";
    }

    public net.minecraft.network.chat.MutableComponent getFormattedName(
            net.minecraft.network.chat.Component name) {
        return new net.minecraft.network.chat.MutableComponent(this.getName());
    }

    public boolean canSeeFriendlyInvisibles() {
        return false;
    }

    public boolean isAllowFriendlyFire() {
        return false;
    }

    public Visibility getNameTagVisibility() {
        return Visibility.ALWAYS;
    }

    public java.util.Optional<TeamColor> getColor() {
        return java.util.Optional.empty();
    }

    public java.util.Collection<String> getPlayers() {
        return java.util.List.of();
    }

    public Visibility getDeathMessageVisibility() {
        return Visibility.ALWAYS;
    }

    public CollisionRule getCollisionRule() {
        return CollisionRule.ALWAYS;
    }
}
