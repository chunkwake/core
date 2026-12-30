package dev.chunkwake.bridge;

import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.audience.Audience;
import net.kyori.adventure.resource.ResourcePackCallback;
import net.kyori.adventure.resource.ResourcePackInfo;
import net.kyori.adventure.resource.ResourcePackRequest;
import net.kyori.adventure.resource.ResourcePackStatus;

/**
 * {@code ServerCommonPacketListenerImpl.packCallbacks}: кто ждёт ответа клиента
 * о ресурс-паке. Окончательный статус снимает ожидание, промежуточный — нет.
 */
final class PackCallbacks {
    /** Порядок {@code ServerboundResourcePackPacket.Action}. */
    private static final ResourcePackStatus[] ACTIONS = {
        ResourcePackStatus.SUCCESSFULLY_LOADED, ResourcePackStatus.DECLINED,
        ResourcePackStatus.FAILED_DOWNLOAD, ResourcePackStatus.ACCEPTED,
        ResourcePackStatus.DOWNLOADED, ResourcePackStatus.INVALID_URL,
        ResourcePackStatus.FAILED_RELOAD, ResourcePackStatus.DISCARDED,
    };

    private final Map<UUID, ResourcePackCallback> waiting = new ConcurrentHashMap<>();

    void expect(ResourcePackRequest request) {
        if (request.callback() == ResourcePackCallback.noOp()) {
            return;
        }
        for (ResourcePackInfo pack : request.packs()) {
            waiting.put(pack.id(), request.callback());
        }
    }

    void received(UUID pack, int action, Audience audience) {
        if (action < 0 || action >= ACTIONS.length) {
            return;
        }
        ResourcePackStatus status = ACTIONS[action];
        ResourcePackCallback callback = status.intermediate() ? waiting.get(pack) : waiting.remove(pack);
        if (callback != null) {
            callback.packEventReceived(pack, status, audience);
        }
    }
}
