package org.bukkit.craftbukkit;

/** CraftBukkit {@code CraftChunk} (CraftEngine). */
public class CraftChunk {
    /** Поля {@code level}/{@code worldServer}, которые ищет CraftChunkProxy. */
    private Object level;

    public CraftChunk() {
    }

    /** Конструктор 26.x: {@code CraftChunk(LevelChunk)}. */
    public CraftChunk(net.minecraft.world.level.chunk.LevelChunk chunk) {
    }

    public static org.bukkit.Chunk newInstance(Object handle) {
        return null;
    }

    public Object getWorld() {
        return this.level;
    }

    public void setWorld(Object world) {
        this.level = world;
    }
}
