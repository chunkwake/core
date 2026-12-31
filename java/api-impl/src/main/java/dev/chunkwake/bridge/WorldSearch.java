package dev.chunkwake.bridge;

import io.papermc.paper.entity.poi.PoiSearchResult;
import io.papermc.paper.entity.poi.PoiType;
import io.papermc.paper.math.Position;
import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import io.papermc.paper.world.chunk.ChunkGenerationState;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Predicate;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.StructureType;
import org.bukkit.World;
import org.bukkit.generator.structure.GeneratedStructure;
import org.bukkit.generator.structure.Structure;
import org.bukkit.generator.structure.StructurePiece;
import org.bukkit.util.BoundingBox;

/** {@code World}: структуры, точки интереса, бой с драконом, правила пустоты. */
interface WorldSearch {
    World world();

    private String query(String line) { return WorldImpl.request(world(), line).trim(); }

    // --- структуры ---

    private static org.bukkit.Registry<Structure> structures() {
        return RegistryAccess.registryAccess().getRegistry(RegistryKey.STRUCTURE);
    }

    default boolean hasStructureAt(Position position, Structure structure) {
        return query("wq structureat " + structure.getKey() + " " + position.blockX() + " " + position.blockY() + " "
                + position.blockZ()).equals("1");
    }

    default java.util.Collection<GeneratedStructure> getStructures(int x, int z) {
        return generated(query("wq structures " + x + " " + z), structures()::get);
    }

    default java.util.Collection<GeneratedStructure> getStructures(int x, int z, Structure structure) {
        com.google.common.base.Preconditions.checkArgument(structure != null, "Structure cannot be null");
        List<GeneratedStructure> out = new ArrayList<>(getStructures(x, z));
        out.removeIf(found -> !found.getStructure().getKey().equals(structure.getKey()));
        return out;
    }

    /** Строки {@code ключ;x0,y0,z0,x1,y1,z1;…} от генератора. */
    static List<GeneratedStructure> generated(String reply,
            java.util.function.Function<NamespacedKey, Structure> lookup) {
        List<GeneratedStructure> out = new ArrayList<>();
        for (String line : reply.split("\n")) {
            String[] parts = line.split(";");
            if (parts.length < 2) {
                continue;
            }
            Structure type = lookup.apply(NamespacedKey.fromString(parts[0]));
            if (type == null) {
                continue;
            }
            List<StructurePiece> pieces = new ArrayList<>(parts.length - 1);
            BoundingBox all = null;
            for (int i = 1; i < parts.length; i++) {
                String[] n = parts[i].split(",");
                BoundingBox box = new BoundingBox(Integer.parseInt(n[0]), Integer.parseInt(n[1]),
                        Integer.parseInt(n[2]), Integer.parseInt(n[3]), Integer.parseInt(n[4]),
                        Integer.parseInt(n[5]));
                all = all == null ? box.clone() : all.union(box);
                pieces.add(Stub.of(StructurePiece.class, new Piece(box)));
            }
            out.add(Stub.of(GeneratedStructure.class, new Generated(type, all, List.copyOf(pieces))));
        }
        return out;
    }

    record Piece(BoundingBox box) {
        public BoundingBox getBoundingBox() { return box.clone(); }
    }

    record Generated(Structure structure, BoundingBox box, List<StructurePiece> pieces) {
        public Structure getStructure() { return structure; }
        public BoundingBox getBoundingBox() { return box.clone(); }
        public java.util.Collection<StructurePiece> getPieces() { return pieces; }
    }

    /** Устаревший поиск по виду структуры: ближайшая из всех структур этого вида. */
    default Location locateNearestStructure(Location origin, StructureType kind, int radius,
            boolean findUnexplored) {
        Location best = null;
        for (Structure structure : structures()) {
            var type = structure.getStructureType();
            if (type == null || !type.getKey().getKey().equalsIgnoreCase(kind.getName())) {
                continue;
            }
            var found = world().locateNearestStructure(origin, structure, radius, findUnexplored);
            if (found != null && (best == null
                    || found.getLocation().distanceSquared(origin) < best.distanceSquared(origin))) {
                best = found.getLocation();
            }
        }
        return best;
    }

    default org.bukkit.util.StructureSearchResult locateNearestStructure(Location origin,
            org.bukkit.generator.structure.StructureType kind, int radius, boolean findUnexplored) {
        org.bukkit.util.StructureSearchResult best = null;
        for (Structure structure : structures()) {
            var type = structure.getStructureType();
            if (type == null || !type.getKey().equals(kind.getKey())) {
                continue;
            }
            var found = world().locateNearestStructure(origin, structure, radius, findUnexplored);
            if (found != null && (best == null || found.getLocation().distanceSquared(origin)
                    < best.getLocation().distanceSquared(origin))) {
                best = found;
            }
        }
        return best;
    }

    // --- точки интереса ---

    private List<PoiSearchResult> pois(Location at, int radius, String occupancy, String types,
            java.util.function.Function<NamespacedKey, PoiType> lookup) {
        String reply = query("wq pois " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ() + " "
                + radius + " " + occupancy + " " + types);
        List<PoiSearchResult> out = new ArrayList<>();
        for (String line : reply.split("\n")) {
            String[] f = line.split(" ");
            if (f.length != 4) {
                continue;
            }
            PoiType type = lookup.apply(NamespacedKey.fromString(f[0]));
            Location location = new Location(world(), Integer.parseInt(f[1]), Integer.parseInt(f[2]),
                    Integer.parseInt(f[3]));
            if (type != null) {
                out.add(Stub.of(PoiSearchResult.class, new Poi(type, location)));
            }
        }
        return out;
    }

    record Poi(PoiType type, Location at) {
        public PoiType poiType() { return type; }
        public Location location() { return at.clone(); }
    }

    private void checkPoi(Location at, int radius, PoiType.Occupancy occupancy) {
        com.google.common.base.Preconditions.checkArgument(at != null, "Location cannot be null");
        com.google.common.base.Preconditions.checkArgument(world().equals(at.getWorld()),
                "The provided location must be in the same world");
        com.google.common.base.Preconditions.checkArgument(radius > 0, "The provided radius must be greater than 0");
        com.google.common.base.Preconditions.checkArgument(occupancy != null, "Occupancy cannot be null");
    }

    private static org.bukkit.Registry<PoiType> poiTypes() {
        return RegistryAccess.registryAccess().getRegistry(RegistryKey.POINT_OF_INTEREST_TYPE);
    }

    default Location locateNearestPoi(Location at, PoiType type, int radius, PoiType.Occupancy occupancy) {
        checkPoi(at, radius, occupancy);
        com.google.common.base.Preconditions.checkArgument(type != null, "PoiType cannot be null");
        var found = pois(at, radius, occupancy.toString(), type.getKey().toString(), key -> type);
        return found.isEmpty() ? null : found.get(0).location();
    }

    default List<PoiSearchResult> locateAllPoiInRange(Location at, Predicate<PoiType> filter, int radius,
            PoiType.Occupancy occupancy) {
        checkPoi(at, radius, occupancy);
        com.google.common.base.Preconditions.checkArgument(filter != null, "The predicate filter must not be null");
        var registry = poiTypes();
        List<PoiSearchResult> out = pois(at, radius, occupancy.toString(), "*", registry::get);
        out.removeIf(found -> !filter.test(found.poiType()));
        return out;
    }

    /** {@code ServerLevel.findLightningRod}: верхний блок столбца, ближайший в 128 блоках; выше него. */
    default Location findLightningRod(Location at) {
        String reply = query("wq pois " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ()
                + " 128 ANY minecraft:lightning_rod");
        for (String line : reply.split("\n")) {
            String[] f = line.split(" ");
            if (f.length != 4) {
                continue;
            }
            int x = Integer.parseInt(f[1]);
            int y = Integer.parseInt(f[2]);
            int z = Integer.parseInt(f[3]);
            if (world().getHighestBlockYAt(x, z, org.bukkit.HeightMap.WORLD_SURFACE) == y) {
                return new Location(world(), x, y + 1, z);
            }
        }
        return null;
    }

    // --- чанки ---

    /** Недогенерированных чанков сервер на диске не держит: готов или нет. */
    default ChunkGenerationState getChunkGenerationState(int x, int z) {
        return world().isChunkGenerated(x, z) ? ChunkGenerationState.GENERATED : ChunkGenerationState.NOT_GENERATED;
    }

    default java.util.concurrent.CompletableFuture<ChunkGenerationState> getChunkGenerationStateAsync(int x, int z) {
        return java.util.concurrent.CompletableFuture.completedFuture(getChunkGenerationState(x, z));
    }

    // --- правила ---

    default java.util.Collection<org.bukkit.Material> getInfiniburn() {
        String tag = switch (world().getEnvironment()) {
            case NETHER -> "infiniburn_nether";
            case THE_END -> "infiniburn_end";
            default -> "infiniburn_overworld";
        };
        return org.bukkit.Bukkit.getTag(org.bukkit.Tag.REGISTRY_BLOCKS, NamespacedKey.minecraft(tag),
                org.bukkit.Material.class).getValues();
    }

    default void setAllowMonsterSpawning(boolean allow) { query("wq monsters " + (allow ? "1" : "0")); }
    default void setSpawnFlags(boolean monsters, boolean animals) {
        setAllowMonsterSpawning(monsters);
        query("wq animals " + (animals ? "1" : "0"));
    }

    default int getTickableTileEntityCount() { return Integer.parseInt(query("wq tickables").trim()); }


    private String[] voidRules(String change) {
        String[] f = query("wq void" + change).split(" ");
        return f.length == 3 ? f : new String[] {"1", "4", "-64"};
    }

    default boolean isVoidDamageEnabled() { return voidRules("")[0].equals("1"); }
    default float getVoidDamageAmount() { return Float.parseFloat(voidRules("")[1]); }
    default double getVoidDamageMinBuildHeightOffset() { return Double.parseDouble(voidRules("")[2]); }
    default void setVoidDamageEnabled(boolean enabled) { voidRules(" on " + (enabled ? "1" : "0")); }
    default void setVoidDamageAmount(float amount) { voidRules(" amount " + amount); }
    default void setVoidDamageMinBuildHeightOffset(double offset) { voidRules(" offset " + offset); }

    // --- бой с драконом ---

    default org.bukkit.boss.DragonBattle getEnderDragonBattle() {
        return query("wq dragon exists").equals("1")
                ? Stub.of(org.bukkit.boss.DragonBattle.class, new Dragon(world())) : null;
    }

    /** {@code CraftDragonBattle}: то из боя, что ведёт сервер. */
    record Dragon(World world) {
        private String ask(String line) { return WorldImpl.request(world, "wq dragon " + line).trim(); }

        public org.bukkit.entity.EnderDragon getEnderDragon() {
            return find(ask("dragon"), org.bukkit.entity.EnderDragon.class).stream().findFirst().orElse(null);
        }

        public Location getEndPortalLocation() {
            String[] f = ask("portal").split(" ");
            return f.length == 3 ? new Location(world, Integer.parseInt(f[0]), Integer.parseInt(f[1]),
                    Integer.parseInt(f[2])) : null;
        }

        public boolean generateEndPortal(boolean withPortals) {
            return ask("generate " + (withPortals ? "1" : "0")).equals("1");
        }

        public boolean hasBeenPreviouslyKilled() { return ask("killed").equals("1"); }
        public void setPreviouslyKilled(boolean killed) { ask("killed " + (killed ? "1" : "0")); }
        public void initiateRespawn() { ask("respawn"); }

        public boolean initiateRespawn(java.util.Collection<org.bukkit.entity.EnderCrystal> crystals) {
            if (crystals == null || crystals.isEmpty()) return false;
            StringBuilder line = new StringBuilder("respawn");
            for (org.bukkit.entity.EnderCrystal crystal : crystals) line.append(' ').append(crystal.getUniqueId());
            return ask(line.toString()).equals("1");
        }

        public org.bukkit.boss.DragonBattle.RespawnPhase getRespawnPhase() {
            return org.bukkit.boss.DragonBattle.RespawnPhase.valueOf(ask("phase").toUpperCase(java.util.Locale.ROOT));
        }

        public boolean setRespawnPhase(org.bukkit.boss.DragonBattle.RespawnPhase phase) {
            if (phase == null || phase == org.bukkit.boss.DragonBattle.RespawnPhase.NONE) {
                throw new IllegalArgumentException("Invalid respawn phase provided: " + phase);
            }
            return ask("phase " + phase.name().toLowerCase(java.util.Locale.ROOT)).equals("1");
        }

        public void resetCrystals() { ask("reset"); }
        public int getGatewayCount() { return 20 - Integer.parseInt(ask("gateways")); }
        public boolean spawnNewGateway() { return ask("gateway").equals("1"); }

        public void spawnNewGateway(io.papermc.paper.math.Position at) {
            ask("gateway " + at.blockX() + " " + at.blockY() + " " + at.blockZ());
        }

        public List<org.bukkit.entity.EnderCrystal> getRespawnCrystals() {
            return find(ask("crystals respawn"), org.bukkit.entity.EnderCrystal.class);
        }

        public List<org.bukkit.entity.EnderCrystal> getHealingCrystals() {
            return find(ask("crystals"), org.bukkit.entity.EnderCrystal.class);
        }

        private <T extends org.bukkit.entity.Entity> List<T> find(String ids, Class<T> type) {
            List<T> out = new java.util.ArrayList<>();
            for (String id : ids.split(" ")) {
                if (id.isEmpty()) continue;
                org.bukkit.entity.Entity e = org.bukkit.Bukkit.getEntity(java.util.UUID.fromString(id));
                if (type.isInstance(e)) out.add(type.cast(e));
            }
            return out;
        }
    }
}
