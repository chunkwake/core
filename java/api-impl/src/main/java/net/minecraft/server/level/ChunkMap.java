package net.minecraft.server.level;

/** NMS {@code ChunkMap} (тип поля ServerChunkCache). */
public class ChunkMap {
    /** Поле, которое ищет CraftEngine (ChunkMapProxy#getWorldGenContext). */
    private net.minecraft.world.level.chunk.status.WorldGenContext worldGenContext =
            new net.minecraft.world.level.chunk.status.WorldGenContext();

    /** Поле, которое ищет CraftEngine (ChunkMapProxy#getGenerator). */
    private net.minecraft.world.level.chunk.ChunkGenerator generator;

    private final ServerLevel level;

    public ChunkMap() {
        this(null);
    }

    public ChunkMap(ServerLevel level) {
        this.level = level;
    }

    /** Кому отправлен чанк; {@code boundaryOnly} на сервере никто не передаёт. */
    public java.util.List<ServerPlayer> getPlayers(net.minecraft.world.level.ChunkPos pos, boolean boundaryOnly) {
        return this.level != null && this.level.getWorld() instanceof org.bukkit.World world
                ? net.minecraft.server.players.PlayerList.handles(world.getPlayersSeeingChunk(pos.x(), pos.z()))
                : java.util.List.of();
    }

    /** {@code ChunkMap.getVisibleChunkIfPresent(long)} (CraftEngine). */
    public Object getVisibleChunkIfPresent(long key) {
        return null;
    }
}
