package net.minecraft;

/** NMS {@code WorldVersion}. */
public interface WorldVersion {
    String name();

    net.minecraft.world.level.storage.DataVersion dataVersion();

    int protocolVersion();

    /** Формат 26.4.1: формат ресурсов и датапаков текущей версии. */
    default net.minecraft.server.packs.metadata.pack.PackFormat packVersion(
            net.minecraft.server.packs.PackType type) {
        return type == net.minecraft.server.packs.PackType.SERVER_DATA
                ? net.minecraft.server.packs.metadata.pack.PackFormat.of(129, 0)
                : net.minecraft.server.packs.metadata.pack.PackFormat.of(104, 0);
    }

    default String getName() {
        return this.name();
    }

    default int getDataVersion() {
        return this.dataVersion().version();
    }

    default int getProtocolVersion() {
        return this.protocolVersion();
    }

    /** Текущая версия мира (26.4.1). */
    final class Current implements WorldVersion {
        public static final Current INSTANCE = new Current();

        private Current() {
        }

        @Override
        public String name() {
            return SharedConstants.VERSION;
        }

        @Override
        public net.minecraft.world.level.storage.DataVersion dataVersion() {
            return new net.minecraft.world.level.storage.DataVersion(SharedConstants.WORLD_VERSION);
        }

        @Override
        public int protocolVersion() {
            return SharedConstants.getProtocolVersion();
        }
    }
}
