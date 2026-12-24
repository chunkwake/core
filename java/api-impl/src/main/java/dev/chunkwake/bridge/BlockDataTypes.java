package dev.chunkwake.bridge;

import java.util.Set;
import org.bukkit.block.data.Rail;
import org.bukkit.block.data.type.Chest;
import org.bukkit.block.data.type.Comparator;
import org.bukkit.block.data.type.Slab;
import org.bukkit.block.data.type.Stairs;
import org.bukkit.block.data.type.StructureBlock;
import org.bukkit.block.data.type.TechnicalPiston;
import org.bukkit.block.data.type.TestBlock;
import org.bukkit.block.data.type.TrialSpawner;
import org.bukkit.block.data.type.Vault;

/**
 * Методы {@code BlockData}, чьи имена совпадают у разных интерфейсов, а типы
 * возврата различаются: в одном классе они не уживутся.
 */
final class BlockDataTypes {
    private BlockDataTypes() {}

    static BlockDataImpl create(Class<?> iface) {
        if (iface == null) {
            return new BlockDataImpl();
        }
        if (Rail.class.isAssignableFrom(iface)) {
            return new RailData();
        }
        if (iface == Stairs.class) {
            return new StairsData();
        }
        if (iface == Slab.class) {
            return new SlabData();
        }
        if (iface == Chest.class) {
            return new ChestData();
        }
        if (TechnicalPiston.class.isAssignableFrom(iface)) {
            return new PistonData();
        }
        if (iface == Comparator.class) {
            return new ComparatorData();
        }
        if (iface == StructureBlock.class) {
            return new StructureData();
        }
        if (iface == TestBlock.class) {
            return new TestData();
        }
        if (iface == TrialSpawner.class) {
            return new TrialData();
        }
        if (iface == Vault.class) {
            return new VaultData();
        }
        if (iface == org.bukkit.block.data.type.RedstoneWire.class) {
            return new WireData();
        }
        return new BlockDataImpl();
    }

    public static final class RailData extends BlockDataImpl {
        public Rail.Shape getShape() { return constant("shape", Rail.Shape.class); }
        public void setShape(Rail.Shape shape) { constant("shape", shape); }
        public Set<Rail.Shape> getShapes() { return constants("shape", Rail.Shape.class); }
    }

    public static final class StairsData extends BlockDataImpl {
        public Stairs.Shape getShape() { return constant("shape", Stairs.Shape.class); }
        public void setShape(Stairs.Shape shape) { constant("shape", shape); }
    }

    public static final class SlabData extends BlockDataImpl {
        public Slab.Type getType() { return constant("type", Slab.Type.class); }
        public void setType(Slab.Type type) { constant("type", type); }
    }

    public static final class ChestData extends BlockDataImpl {
        public Chest.Type getType() { return constant("type", Chest.Type.class); }
        public void setType(Chest.Type type) { constant("type", type); }
    }

    public static final class PistonData extends BlockDataImpl {
        public TechnicalPiston.Type getType() { return constant("type", TechnicalPiston.Type.class); }
        public void setType(TechnicalPiston.Type type) { constant("type", type); }
    }

    public static final class ComparatorData extends BlockDataImpl {
        public Comparator.Mode getMode() { return constant("mode", Comparator.Mode.class); }
        public void setMode(Comparator.Mode mode) { constant("mode", mode); }
    }

    public static final class StructureData extends BlockDataImpl {
        public StructureBlock.Mode getMode() { return constant("mode", StructureBlock.Mode.class); }
        public void setMode(StructureBlock.Mode mode) { constant("mode", mode); }
    }

    public static final class TestData extends BlockDataImpl {
        public TestBlock.Mode getMode() { return constant("mode", TestBlock.Mode.class); }
        public void setMode(TestBlock.Mode mode) { constant("mode", mode); }
    }

    public static final class TrialData extends BlockDataImpl {
        public TrialSpawner.State getTrialSpawnerState() {
            return constant("trial_spawner_state", TrialSpawner.State.class);
        }
        public void setTrialSpawnerState(TrialSpawner.State s) { constant("trial_spawner_state", s); }
    }

    public static final class VaultData extends BlockDataImpl {
        public Vault.State getVaultState() { return constant("vault_state", Vault.State.class); }
        public void setVaultState(Vault.State s) { constant("vault_state", s); }
    }

    public static final class WireData extends BlockDataImpl {
        public org.bukkit.block.data.type.RedstoneWire.Connection getFace(org.bukkit.block.BlockFace face) {
            return constant(sideProp(face), org.bukkit.block.data.type.RedstoneWire.Connection.class);
        }
        public void setFace(org.bukkit.block.BlockFace face,
                org.bukkit.block.data.type.RedstoneWire.Connection connection) {
            constant(sideProp(face), connection);
        }
    }
}
