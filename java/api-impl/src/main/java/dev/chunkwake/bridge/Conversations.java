package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.logging.Level;
import org.bukkit.Bukkit;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ConversationAbandonedEvent;
import org.bukkit.conversations.ManuallyAbandonedConversationCanceller;

/** {@code ConversationTracker}: очередь разговоров игрока, говорит первый. */
final class Conversations {
    /** Сколько игроков сейчас в разговоре: от этого зависит, слушать ли чат. */
    private static final AtomicInteger BUSY = new AtomicInteger();

    private LinkedList<Conversation> queue = new LinkedList<>();

    static boolean any() { return BUSY.get() > 0; }

    private static void changed(boolean was, boolean now) {
        if (was != now) {
            BUSY.addAndGet(now ? 1 : -1);
            Bridge.server.listenersChanged();
        }
    }

    synchronized boolean begin(Conversation c) {
        if (!queue.contains(c)) {
            boolean was = active();
            queue.addLast(c);
            changed(was, true);
            if (queue.getFirst() == c) {
                c.begin();
                c.outputNextPrompt();
            }
        }
        return true;
    }

    synchronized void abandon(Conversation c, ConversationAbandonedEvent details) {
        if (queue.isEmpty()) {
            return;
        }
        if (queue.getFirst() == c) {
            c.abandon(details);
        }
        // `abandon` мог уже убрать разговор: плагин завершает его и из подсказки.
        boolean was = active();
        queue.remove(c);
        changed(was, active());
        if (!queue.isEmpty()) {
            queue.getFirst().outputNextPrompt();
        }
    }

    synchronized void abandonAll() {
        List<Conversation> old = new ArrayList<>(queue);
        boolean was = active();
        queue = new LinkedList<>();
        changed(was, false);
        for (Conversation c : old) {
            try {
                c.abandon(new ConversationAbandonedEvent(c, new ManuallyAbandonedConversationCanceller()));
            } catch (Throwable e) {
                Bukkit.getLogger().log(Level.SEVERE, "Unexpected exception while abandoning a conversation", e);
            }
        }
    }

    synchronized void accept(String input) {
        if (!active()) {
            return;
        }
        Conversation c = queue.getFirst();
        try {
            c.acceptInput(input);
        } catch (Throwable e) {
            var plugin = c.getContext().getPlugin();
            plugin.getLogger().log(Level.WARNING, "Plugin " + plugin.getPluginMeta().getDisplayName()
                    + " generated an exception whilst handling conversation input", e);
        }
    }

    synchronized boolean active() { return !queue.isEmpty(); }

    synchronized boolean modal() { return active() && queue.getFirst().isModal(); }
}
