package net.minecraft.world.scores;

/** NMS-заглушка {@code PlayerTeam} (CommandAPI/CraftEngine). */
public class PlayerTeam extends Team {
    private final net.minecraft.world.scores.Scoreboard scoreboard;
    private final String name;
    /** Поле, которое ищет CraftEngine (PlayerTeamProxy#getColor). */
    private java.util.Optional<TeamColor> color = java.util.Optional.empty();

    public PlayerTeam() {
        this(null, "");
    }

    public PlayerTeam(net.minecraft.world.scores.Scoreboard scoreboard, String name) {
        this.scoreboard = scoreboard;
        this.name = name;
    }

    public String getName() {
        return this.name;
    }

    public java.util.Optional<TeamColor> getColor() {
        return this.color;
    }

    public void setColor(TeamColor color) {
        this.color = java.util.Optional.ofNullable(color);
    }

    public void setColor(java.util.Optional<TeamColor> color) {
        this.color = color == null ? java.util.Optional.empty() : color;
    }
}
