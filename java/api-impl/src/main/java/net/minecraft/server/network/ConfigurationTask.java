package net.minecraft.server.network;

/** NMS {@code ConfigurationTask}: задача configuration-фазы (CraftEngine). */
public interface ConfigurationTask {
    void start(java.util.function.Consumer<net.minecraft.network.protocol.Packet<?>> taskFinisher);

    default boolean tick() {
        return true;
    }

    Type type();

    /** В 26.3 Type — record с одним String id. */
    record Type(String id) {
    }
}
