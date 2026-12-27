package dev.chunkwake.eventprobe;

import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;
import org.bukkit.scoreboard.Objective;
import org.bukkit.scoreboard.Scoreboard;
import org.bukkit.scoreboard.Team;

/** Своё табло игрока; что приходит клиенту, смотрит бот {@code scoreboard_probe}. */
final class BoardCheck {
    private static Scoreboard board;
    private static Objective side;
    private static Team team;

    private BoardCheck() { }

    static void run(Player p, String step) {
        switch (step) {
            case "new" -> {
                board = Bukkit.getScoreboardManager().getNewScoreboard();
                side = board.registerNewObjective("side", Criteria.DUMMY, Component.text("Табло"));
                side.setDisplaySlot(DisplaySlot.SIDEBAR);
                side.getScore("a").setScore(1);
                side.getScore("b").setScore(2);
                team = board.registerNewTeam("lines");
                team.addEntry("a");
                p.setScoreboard(board);
            }
            case "edit" -> {
                side.getScore("a").setScore(5);
                side.getScore("b").setScore(2); // то же значение
                team.prefix(Component.text("1. "));
            }
            case "again" -> p.setScoreboard(board);
            case "hidden" -> board.registerNewObjective("later", Criteria.DUMMY, Component.text("x"))
                    .getScore("a").setScore(1);
            case "reset" -> {
                board.resetScores("b");
                team.removeEntry("a");
            }
            default -> p.setScoreboard(Bukkit.getScoreboardManager().getMainScoreboard());
        }
        p.sendMessage("board " + step + " " + (p.getScoreboard() == board));
    }
}
