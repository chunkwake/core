package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ConcurrentLinkedQueue;
import org.bukkit.event.world.ChunkLoadEvent;
import org.bukkit.event.world.EntitiesLoadEvent;
import org.bukkit.plugin.PluginManager;

/**
 * {@link ChunkLoadEvent} из Rust.
 *
 * <p>Rust присылает координаты загруженного чанка в event-канал (kind 52);
 * здесь они складываются в очередь и вызываются на тике сервера, то есть
 * в главном потоке, как в Paper. Так squaremap и другие плагины получают
 * событие загрузки чанка и могут отрисовать/обновить карту.
 */
final class ChunkEvents {
    private record Load(WorldImpl world, int x, int z, boolean isNew) {}

    private static final ConcurrentLinkedQueue<Load> QUEUE = new ConcurrentLinkedQueue<>();

    private ChunkEvents() {}

    static void queue(WorldImpl world, int x, int z, boolean isNew) {
        if (world != null) {
            QUEUE.add(new Load(world, x, z, isNew));
        }
    }

    /** Вызывается из {@link Bridge#tick()} (главный поток сервера). */
    static void tick(PluginManager plugins) {
        boolean chunks = ChunkLoadEvent.getHandlerList().getRegisteredListeners().length > 0;
        boolean entities = EntitiesLoadEvent.getHandlerList().getRegisteredListeners().length > 0;
        if (!chunks && !entities) {
            QUEUE.clear();
            return;
        }
        int fired = 0;
        Load load;
        while (fired < 512 && (load = QUEUE.poll()) != null) {
            var chunk = ChunkImpl.api(load.world, load.x, load.z);
            if (chunks) {
                plugins.callEvent(new ChunkLoadEvent(chunk, load.isNew));
            }
            if (entities) {
                plugins.callEvent(new EntitiesLoadEvent(chunk, new ArrayList<>(List.of(chunk.getEntities()))));
            }
            fired++;
        }
    }
}
