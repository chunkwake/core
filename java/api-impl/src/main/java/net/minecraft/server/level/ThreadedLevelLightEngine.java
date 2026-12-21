package net.minecraft.server.level;

/** NMS {@code ThreadedLevelLightEngine} (заглушка для WorldGenContext, CraftEngine). */
public class ThreadedLevelLightEngine {
    public ThreadedLevelLightEngine() {
    }

    /** {@code waitForPendingTasks(int, int)} (CraftEngine). */
    public java.util.concurrent.CompletableFuture<Void> waitForPendingTasks(int x, int z) {
        return java.util.concurrent.CompletableFuture.completedFuture(null);
    }

    /** {@code checkBlock(BlockPos)} (CraftEngine). */
    public void checkBlock(net.minecraft.core.BlockPos pos) {
    }
}
