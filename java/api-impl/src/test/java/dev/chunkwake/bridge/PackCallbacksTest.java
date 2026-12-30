package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.net.URI;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.resource.ResourcePackInfo;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.resource.ResourcePackStatus;
import org.junit.jupiter.api.Test;

/** Как {@code ServerCommonPacketListenerImpl.handleResourcePackResponse}. */
class PackCallbacksTest {
    @Test
    void finalStatusEndsTheWait() {
        UUID id = new UUID(0, 7);
        List<ResourcePackStatus> seen = new ArrayList<>();
        var callbacks = new PackCallbacks();
        callbacks.expect(ResourcePackRequest.resourcePackRequest()
                .packs(ResourcePackInfo.resourcePackInfo(id, URI.create("https://a.example/p.zip"), "00"))
                .callback((pack, status, audience) -> {
                    assertEquals(id, pack);
                    seen.add(status);
                }).build());
        callbacks.received(new UUID(0, 8), 0, Audience.empty());
        callbacks.received(id, 3, Audience.empty());
        callbacks.received(id, 4, Audience.empty());
        callbacks.received(id, 0, Audience.empty());
        callbacks.received(id, 7, Audience.empty());
        callbacks.received(id, 99, Audience.empty());
        assertEquals(List.of(ResourcePackStatus.ACCEPTED, ResourcePackStatus.DOWNLOADED,
                ResourcePackStatus.SUCCESSFULLY_LOADED), seen);
    }
}
