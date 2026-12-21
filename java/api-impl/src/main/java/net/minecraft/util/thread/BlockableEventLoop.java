package net.minecraft.util.thread;

/** NMS {@code BlockableEventLoop} (CraftEngine: постановка задачи в главный поток). */
public abstract class BlockableEventLoop<R extends Runnable> {
    public void scheduleOnMain(Runnable task) {
    }

    public void execute(Runnable task) {
        this.scheduleOnMain(task);
    }

    public void executeBlocking(Runnable task) {
        if (task != null) {
            task.run();
        }
    }

    public boolean isSameThread() {
        return true;
    }

    public boolean scheduleExecutables() {
        return true;
    }
}
