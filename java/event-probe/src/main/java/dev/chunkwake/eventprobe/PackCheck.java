package dev.chunkwake.eventprobe;

import io.papermc.paper.event.connection.configuration.AsyncPlayerConnectionConfigureEvent;
import java.net.URI;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import net.kyori.adventure.resource.ResourcePackInfo;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.resource.ResourcePackStatus;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;

/**
 * Ресурс-пак до входа в мир: плагин держит соединение, пока обратный вызов не
 * получит окончательный статус клиента. {@code CHUNKWAKE_PACK_PROBE=1}.
 */
final class PackCheck implements Listener {
    private final Consumer<String> out;

    PackCheck(Consumer<String> out) {
        this.out = out;
    }

    @EventHandler
    public void onConfigure(AsyncPlayerConnectionConfigureEvent event) {
        UUID id = UUID.randomUUID();
        var done = new CompletableFuture<ResourcePackStatus>();
        long started = System.nanoTime();
        event.getConnection().getAudience().sendResourcePacks(ResourcePackRequest.resourcePackRequest()
                .packs(ResourcePackInfo.resourcePackInfo(id, URI.create("http://127.0.0.1:9/pack.zip"),
                        "0".repeat(40)))
                .replace(true)
                .callback((pack, status, audience) -> {
                    out.accept("pack " + status + (pack.equals(id) ? "" : " failed: other id"));
                    if (!status.intermediate()) {
                        done.complete(status);
                    }
                }).build());
        try {
            out.accept("pack done " + done.get(10, TimeUnit.SECONDS) + " in "
                    + (System.nanoTime() - started) / 1_000_000 + " ms");
        } catch (Exception e) {
            out.accept("pack failed: no answer, " + e);
        }
    }
}
