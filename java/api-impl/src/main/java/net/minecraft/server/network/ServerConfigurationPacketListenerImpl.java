package net.minecraft.server.network;

import java.util.Queue;
import java.util.concurrent.ConcurrentLinkedQueue;

/**
 * NMS {@code ServerConfigurationPacketListenerImpl}.
 *
 * <p>Emotecraft читает поле {@code configurationTasks} через VarHandle,
 * чтобы дождаться завершения configuration-задач.
 */
public class ServerConfigurationPacketListenerImpl extends ServerCommonPacketListenerImpl {
    public final Queue<Runnable> configurationTasks = new ConcurrentLinkedQueue<>();

    /** {@code startNextTask()} (CraftEngine). */
    public void startNextTask() {
    }

    /** {@code returnToWorld()} (CraftEngine). */
    public void returnToWorld() {
    }

    public ServerConfigurationPacketListenerImpl() {
        super();
    }

    /** Поле, которое ищет CraftEngine (getCurrentTask). */
    private Object currentTask;

    /** {@code finishCurrentTask(ConfigurationTask.Type)} (CraftEngine). */
    public void finishCurrentTask(ConfigurationTask.Type type) {
    }
}
