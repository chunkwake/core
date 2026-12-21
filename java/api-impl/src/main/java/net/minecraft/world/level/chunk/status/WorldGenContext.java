package net.minecraft.world.level.chunk.status;

/** NMS {@code WorldGenContext} (CraftEngine). */
public class WorldGenContext {
    private Object level;
    private Object generator;
    private Object structureManager;
    private Object lightEngine;
    private java.util.concurrent.Executor mainThreadExecutor;
    private Object unsavedListener;
    private Object mainThreadMailBox;

    public WorldGenContext() {
    }

    /** Конструктор 1.21.2+ (26.3): шесть параметров. */
    public WorldGenContext(net.minecraft.server.level.ServerLevel level,
            net.minecraft.world.level.chunk.ChunkGenerator generator,
            net.minecraft.world.level.levelgen.structure.templatesystem.StructureTemplateManager structureManager,
            net.minecraft.server.level.ThreadedLevelLightEngine lightEngine,
            java.util.concurrent.Executor mainThreadExecutor,
            net.minecraft.world.level.chunk.LevelChunk.UnsavedListener unsavedListener) {
        this.level = level;
        this.generator = generator;
        this.structureManager = structureManager;
        this.lightEngine = lightEngine;
        this.mainThreadExecutor = mainThreadExecutor;
        this.unsavedListener = unsavedListener;
    }
}
