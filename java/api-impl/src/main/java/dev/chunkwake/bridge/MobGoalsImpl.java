package dev.chunkwake.bridge;

import com.destroystokyo.paper.entity.ai.Goal;
import com.destroystokyo.paper.entity.ai.GoalKey;
import com.destroystokyo.paper.entity.ai.GoalType;
import com.destroystokyo.paper.entity.ai.MobGoals;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Comparator;
import java.util.EnumSet;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Predicate;
import java.util.logging.Level;
import org.bukkit.Bukkit;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Mob;

/**
 * {@code PaperMobGoals}: цели плагинов работают здесь по правилам
 * {@code GoalSelector}, ванильные живут в Rust. Наружу они видны по одной, с
 * ключами {@code VanillaGoal}; снимаются и возвращаются тоже по одной. Пока
 * цель плагина занимает те же признаки, ванильные уступают ей.
 * Мобы, чьё поведение в Rust не разложено на цели, отдают его двумя наборами.
 */
final class MobGoalsImpl implements MobGoals {
    static final MobGoalsImpl INSTANCE = new MobGoalsImpl();
    private static final int REST_GOALS = 1;
    private static final int REST_TARGETS = 2;

    private static final class Entry {
        final int priority;
        final Goal<Mob> goal;
        boolean running;

        Entry(int priority, Goal<Mob> goal) {
            this.priority = priority;
            this.goal = goal;
        }
    }

    /** Ванильный набор моба одной целью: снимается, но сама ничего не делает. */
    private record Native(GoalKey<Mob> key, EnumSet<GoalType> types) implements Goal<Mob> {
        @Override public boolean shouldActivate() { return false; }
        @Override public GoalKey<Mob> getKey() { return key; }
        @Override public EnumSet<GoalType> getTypes() { return EnumSet.copyOf(types); }
    }

    /** Одна ванильная цель: {@code list} и {@code at} — её место в селекторах Rust. */
    private record Vanilla(GoalKey<Mob> key, EnumSet<GoalType> types, int list, int at) implements Goal<Mob> {
        @Override public boolean shouldActivate() { return false; }
        @Override public GoalKey<Mob> getKey() { return key; }
        @Override public EnumSet<GoalType> getTypes() { return EnumSet.copyOf(types); }

        void set(Mob mob, boolean on) {
            WorldImpl.request(mob.getWorld(), "mob goal " + mob.getEntityId() + " " + list + " " + at
                    + (on ? " 1" : " 0"));
        }
    }

    /** Ключи {@code VanillaGoal}: у каждого свой класс моба, а он входит в равенство. */
    private static final Map<String, GoalKey<?>> KEYS = new java.util.HashMap<>();

    static {
        for (var field : com.destroystokyo.paper.entity.ai.VanillaGoal.class.getFields()) {
            try {
                if (field.get(null) instanceof GoalKey<?> key) {
                    KEYS.put(key.getNamespacedKey().getKey(), key);
                }
            } catch (IllegalAccessException e) {
                throw new IllegalStateException(e);
            }
        }
    }

    /** Строка {@code список номер флаги идёт ключ}. */
    @SuppressWarnings("unchecked")
    static Goal<Mob> vanilla(String line) {
        String[] f = line.split(" ");
        int flags = Integer.parseInt(f[2]);
        EnumSet<GoalType> types = EnumSet.noneOf(GoalType.class);
        if ((flags & 1) != 0) types.add(GoalType.MOVE);
        if ((flags & 2) != 0) types.add(GoalType.LOOK);
        if ((flags & 4) != 0) types.add(GoalType.JUMP);
        if ((flags & 8) != 0) types.add(GoalType.TARGET);
        if (types.isEmpty()) types.add(GoalType.UNKNOWN_BEHAVIOR);
        GoalKey<?> key = KEYS.get(f[4]);
        return new Vanilla(key != null ? (GoalKey<Mob>) key : GoalKey.of(Mob.class, NamespacedKey.minecraft(f[4])),
                types, Integer.parseInt(f[0]), Integer.parseInt(f[1]));
    }

    private static final Goal<Mob> BEHAVIOUR = new Native(
            GoalKey.of(Mob.class, NamespacedKey.minecraft("behaviour")),
            EnumSet.of(GoalType.MOVE, GoalType.LOOK, GoalType.JUMP));
    private static final Goal<Mob> TARGETING = new Native(
            GoalKey.of(Mob.class, NamespacedKey.minecraft("targeting")), EnumSet.of(GoalType.TARGET));

    private static final class Brain {
        final Mob mob;
        final int id;
        final List<Entry> goals = new ArrayList<>();
        /** Снятые плагином ванильные наборы. */
        int cleared;
        boolean aware = true;
        int sent;

        Brain(Mob mob) {
            this.mob = mob;
            this.id = mob.getEntityId();
        }

        /** Каким ванильным наборам сейчас уступить. */
        void rest() {
            int bits = cleared | (aware ? 0 : REST_GOALS | REST_TARGETS);
            for (Entry e : goals) {
                if (e.running) {
                    var types = e.goal.getTypes();
                    if (types.contains(GoalType.TARGET)) {
                        bits |= REST_TARGETS;
                    }
                    if (types.contains(GoalType.MOVE) || types.contains(GoalType.LOOK)
                            || types.contains(GoalType.JUMP)) {
                        bits |= REST_GOALS;
                    }
                }
            }
            if (bits != sent) {
                sent = bits;
                WorldImpl.request(mob.getWorld(), "mob rest " + id + " " + bits);
            }
        }
    }

    private final Map<UUID, Brain> brains = new ConcurrentHashMap<>();
    private long now;

    private MobGoalsImpl() {}

    /** Есть ли кого тикать: без целей плагинов цена — одна проверка. */
    boolean active() { return !brains.isEmpty(); }

    private Brain brain(Mob mob) {
        Brain b = brains.computeIfAbsent(mob.getUniqueId(), id -> new Brain(mob));
        Bridge.setFlag(Bridge.FLAG_HAS_TASKS, 1);
        return b;
    }

    boolean isAware(Mob mob) {
        Brain b = brains.get(mob.getUniqueId());
        return b == null || b.aware;
    }

    void setAware(Mob mob, boolean aware) {
        if (aware != isAware(mob)) {
            Brain b = brain(mob);
            b.aware = aware;
            b.rest();
        }
    }

    /** {@code GoalSelector.tick}: полный проход через тик со сдвигом на номер сущности. */
    void tick() {
        now++;
        for (var it = brains.values().iterator(); it.hasNext(); ) {
            Brain b = it.next();
            if (!b.mob.isValid()) {
                b.goals.stream().filter(e -> e.running).forEach(MobGoalsImpl::stop);
                it.remove();
                continue;
            }
            if ((now + b.id) % 2 != 0 || !b.aware) {
                continue;
            }
            List<Entry> goals = List.copyOf(b.goals);
            for (Entry e : goals) {
                if (e.running && !ask(e, e.goal::shouldStayActive)) {
                    stop(e);
                }
            }
            for (Entry e : goals) {
                if (e.running) {
                    continue;
                }
                List<Entry> rivals = goals.stream().filter(o -> o.running && clash(e, o)).toList();
                // `WrappedGoal.canBeReplacedBy`: прерывается только менее важная цель.
                if (rivals.stream().allMatch(o -> e.priority < o.priority)
                        && ask(e, e.goal::shouldActivate)) {
                    rivals.forEach(MobGoalsImpl::stop);
                    e.running = true;
                    call(e, e.goal::start);
                }
            }
            b.rest();
            for (Entry e : goals) {
                if (e.running) {
                    call(e, e.goal::tick);
                }
            }
        }
    }

    private static boolean clash(Entry a, Entry b) {
        for (GoalType type : a.goal.getTypes()) {
            if (type != GoalType.UNKNOWN_BEHAVIOR && b.goal.getTypes().contains(type)) {
                return true;
            }
        }
        return false;
    }

    private static void stop(Entry e) {
        e.running = false;
        call(e, e.goal::stop);
    }

    private static void call(Entry e, Runnable body) {
        ask(e, () -> {
            body.run();
            return true;
        });
    }

    private static boolean ask(Entry e, java.util.function.BooleanSupplier body) {
        try {
            return body.getAsBoolean();
        } catch (Throwable t) {
            Bukkit.getLogger().log(Level.SEVERE, "Mob goal " + e.goal.getKey() + " failed", t);
            return false;
        }
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends Mob> void addGoal(T mob, int priority, Goal<T> goal) {
        if (goal instanceof Vanilla v) {
            v.set(mob, true);
            return;
        }
        Brain b = brain(mob);
        if (goal instanceof Native) {
            b.cleared &= goal == TARGETING ? ~REST_TARGETS : ~REST_GOALS;
            b.rest();
            return;
        }
        b.goals.add(new Entry(priority, (Goal<Mob>) goal));
        b.goals.sort(Comparator.comparingInt(e -> e.priority));
    }

    @Override
    public <T extends Mob> void removeGoal(T mob, Goal<T> goal) {
        if ((Goal<?>) goal instanceof Vanilla v) {
            v.set(mob, false);
            return;
        }
        if (goal instanceof Native) {
            Brain b = brain(mob);
            b.cleared |= goal == TARGETING ? REST_TARGETS : REST_GOALS;
            b.rest();
            return;
        }
        Brain b = brains.get(mob.getUniqueId());
        if (b != null) {
            b.goals.removeIf(e -> {
                if (e.goal != goal) {
                    return false;
                }
                if (e.running) {
                    stop(e);
                }
                return true;
            });
            b.rest();
        }
    }

    @Override
    public <T extends Mob> void removeAllGoals(T mob) { getAllGoals(mob).forEach(g -> removeGoal(mob, g)); }

    @Override
    public <T extends Mob> void removeAllGoals(T mob, GoalType type) {
        getAllGoals(mob, type).forEach(g -> removeGoal(mob, g));
    }

    @Override
    public <T extends Mob> void removeGoal(T mob, GoalKey<T> key) { getGoals(mob, key).forEach(g -> removeGoal(mob, g)); }

    @Override
    public <T extends Mob> boolean hasGoal(T mob, GoalKey<T> key) { return getGoal(mob, key) != null; }

    @Override
    public <T extends Mob> Goal<T> getGoal(T mob, GoalKey<T> key) {
        return getGoals(mob, key).stream().findFirst().orElse(null);
    }

    @Override
    public <T extends Mob> Collection<Goal<T>> getGoals(T mob, GoalKey<T> key) {
        return list(mob, false, g -> g.getKey().equals(key));
    }

    @Override
    public <T extends Mob> Collection<Goal<T>> getAllGoals(T mob) { return list(mob, false, g -> true); }

    @Override
    public <T extends Mob> Collection<Goal<T>> getAllGoals(T mob, GoalType type) {
        return list(mob, false, g -> has(g, type));
    }

    @Override
    public <T extends Mob> Collection<Goal<T>> getAllGoalsWithout(T mob, GoalType type) {
        return list(mob, false, g -> !has(g, type));
    }

    @Override
    public <T extends Mob> Collection<Goal<T>> getRunningGoals(T mob) { return list(mob, true, g -> true); }

    @Override
    public <T extends Mob> Collection<Goal<T>> getRunningGoals(T mob, GoalType type) {
        return list(mob, true, g -> has(g, type));
    }

    @Override
    public <T extends Mob> Collection<Goal<T>> getRunningGoalsWithout(T mob, GoalType type) {
        return list(mob, true, g -> !has(g, type));
    }

    private static boolean has(Goal<?> goal, GoalType type) {
        var types = goal.getTypes();
        return type == GoalType.UNKNOWN_BEHAVIOR ? types.isEmpty() || types.contains(type) : types.contains(type);
    }

    @SuppressWarnings("unchecked")
    private <T extends Mob> Collection<Goal<T>> list(T mob, boolean running, Predicate<Goal<Mob>> keep) {
        List<Goal<Mob>> out = new ArrayList<>();
        Brain b = brains.get(mob.getUniqueId());
        String own = WorldImpl.request(mob.getWorld(), "mob goals " + mob.getEntityId());
        if (own.equals("?")) {
            int off = b == null ? 0 : running ? b.sent : b.cleared;
            if ((off & REST_GOALS) == 0) {
                out.add(BEHAVIOUR);
            }
            if ((off & REST_TARGETS) == 0) {
                out.add(TARGETING);
            }
        } else {
            own.lines().filter(line -> !running || line.split(" ")[3].equals("1"))
                    .forEach(line -> out.add(vanilla(line)));
        }
        if (b != null) {
            b.goals.stream().filter(e -> !running || e.running).forEach(e -> out.add(e.goal));
        }
        out.removeIf(keep.negate());
        return (Collection<Goal<T>>) (Collection<?>) out;
    }
}
