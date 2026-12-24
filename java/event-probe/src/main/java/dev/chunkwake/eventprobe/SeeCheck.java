package dev.chunkwake.eventprobe;

import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.entity.TextDisplay;
import org.bukkit.plugin.Plugin;

/** Скрытие сущностей; что из этого видит клиент, смотрит бот {@code visibility_probe}. */
final class SeeCheck {
    private static TextDisplay label;

    private SeeCheck() { }

    static void run(Plugin plugin, Player p, String step) {
        Player other = Bukkit.getPlayerExact("probe2");
        switch (step) {
            case "ids" -> {
                label = p.getWorld().spawn(p.getLocation().add(1, 0, 1), TextDisplay.class, d -> {
                    d.text(Component.text("только для своих"));
                    d.setVisibleByDefault(false);
                });
                p.sendMessage("ids " + other.getEntityId() + " " + label.getEntityId() + " end");
            }
            case "hide" -> {
                p.hidePlayer(plugin, other);
                p.sendMessage("see " + p.canSee(other) + " " + other.canSee(p));
            }
            case "show" -> {
                p.showPlayer(plugin, other);
                p.sendMessage("see " + p.canSee(other));
            }
            case "label" -> {
                boolean before = p.canSee(label);
                p.showEntity(plugin, label);
                p.sendMessage("see " + before + " " + p.canSee(label) + " " + other.canSee(label));
            }
            case "unlabel" -> p.hideEntity(plugin, label);
            case "all" -> label.setVisibleByDefault(true);
            default -> label.remove();
        }
    }
}
