package io.papermc.paper.registry.event;

import io.papermc.paper.plugin.bootstrap.BootstrapContext;
import io.papermc.paper.plugin.lifecycle.event.types.LifecycleEventType;
import io.papermc.paper.registry.RegistryBuilder;
import io.papermc.paper.registry.event.type.RegistryEntryAddEventType;

/**
 * Провайдер {@code RegistryEvents} (paper-api находит его через ServiceLoader).
 * Обработчики хранит и выполняет {@code dev.chunkwake.bridge.RegistryEdit}.
 */
public final class ChunkwakeRegistryEventTypeProvider implements RegistryEventTypeProvider {

    public ChunkwakeRegistryEventTypeProvider() {
    }

    @Override
    public <T, B extends RegistryBuilder<T>> RegistryEntryAddEventType<T, B> registryEntryAdd(
            RegistryEventProvider<T, B> provider) {
        return dev.chunkwake.bridge.RegistryEdit.entryAddType(provider);
    }

    @Override
    public <T, B extends RegistryBuilder<T>>
            LifecycleEventType.Prioritizable<BootstrapContext, RegistryComposeEvent<T, B>> registryCompose(
                    RegistryEventProvider<T, B> provider) {
        return dev.chunkwake.bridge.RegistryEdit.composeType(provider);
    }
}
