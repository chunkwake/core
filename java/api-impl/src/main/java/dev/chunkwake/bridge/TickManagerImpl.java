package dev.chunkwake.bridge;

import org.bukkit.ServerTickManager;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Player;

/** {@link ServerTickManager} над {@code /tick}: `srv tick` → `частота заморожен шаги спринт`. */
final class TickManagerImpl implements ServerTickManager {
    private static double get(int i) {
        String[] f = Bridge.world("srv tick").trim().split(" ");
        return f.length > i ? Double.parseDouble(f[i]) : i == 0 ? 20 : 0;
    }

    private static boolean run(String op) { return "1".equals(Bridge.world("srv tick " + op).trim()); }

    @Override public boolean isRunningNormally() { return !isFrozen() || isStepping(); }
    @Override public boolean isStepping() { return get(2) > 0; }
    @Override public boolean isSprinting() { return get(3) > 0; }
    @Override public boolean isFrozen() { return get(1) != 0; }
    @Override public float getTickRate() { return (float) get(0); }

    @Override public void setTickRate(float rate) {
        if (rate < 1.0F || rate > 10_000F) {
            throw new IllegalArgumentException("The given tick rate must not be less than 1.0 or greater than 10,000.0");
        }
        run("rate " + rate);
    }

    @Override public void setFrozen(boolean frozen) { run("freeze " + (frozen ? 1 : 0)); }
    @Override public boolean stepGameIfFrozen(int ticks) { return run("step " + ticks); }
    @Override public boolean stopStepping() { return run("stepstop"); }
    @Override public boolean requestGameToSprint(int ticks) { return run("sprint " + ticks); }
    @Override public boolean stopSprinting() { return run("sprintstop"); }
    @Override public boolean isFrozen(Entity entity) { return !isRunningNormally() && !(entity instanceof Player); }
    @Override public int getFrozenTicksToRun() { return (int) get(2); }
}
