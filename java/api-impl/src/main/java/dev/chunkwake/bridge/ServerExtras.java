package dev.chunkwake.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.inventory.ItemStack;

/** {@code Server}: шаблоны структур, датапаки, карты исследователя. */
interface ServerExtras {
    private static String ask(String line) { return Bridge.world(line).trim(); }

    // --- шаблоны структур ---

    final class Structures {
        private static StructureImpl.Manager manager;

        private static File file(String reply) { return reply.isEmpty() ? null : new File(reply); }
    }

    default org.bukkit.structure.StructureManager getStructureManager() {
        synchronized (Structures.class) {
            if (Structures.manager == null) {
                Structures.manager = new StructureImpl.Manager(
                        key -> Structures.file(ask("srv structurefile " + key)),
                        key -> {
                            String dir = ask("srv structuredir");
                            return new File(dir.isEmpty() ? "world/generated" : dir,
                                    key.getNamespace() + "/structure/" + key.getKey() + ".nbt");
                        });
            }
            return Structures.manager.api;
        }
    }

    // --- датапаки ---

    default io.papermc.paper.datapack.DatapackManager getDatapackManager() {
        return Stub.of(io.papermc.paper.datapack.DatapackManager.class, new Packs());
    }

    final class Packs {
        /** Набор читается с диска при каждом обращении. */
        public void refreshPacks() {}

        private List<io.papermc.paper.datapack.Datapack> list(boolean enabledOnly) {
            List<io.papermc.paper.datapack.Datapack> out = new ArrayList<>();
            for (String line : ask("srv datapacks").split("\n")) {
                int space = line.lastIndexOf(' ');
                if (space > 0 && (!enabledOnly || line.endsWith(" 1"))) {
                    out.add(Stub.of(io.papermc.paper.datapack.Datapack.class, new Pack(line.substring(0, space))));
                }
            }
            return out;
        }

        public java.util.Collection<io.papermc.paper.datapack.Datapack> getPacks() { return list(false); }
        public java.util.Collection<io.papermc.paper.datapack.Datapack> getEnabledPacks() { return list(true); }

        public io.papermc.paper.datapack.Datapack getPack(String name) {
            return list(false).stream().filter(pack -> pack.getName().equals(name)).findFirst().orElse(null);
        }
    }

    record Pack(String name) {
        public String getName() { return name; }
        public Component computeDisplayName() { return Component.text(name); }
        public boolean isRequired() { return name.equals("vanilla"); }

        public boolean isEnabled() { return ask("srv datapacks").lines().anyMatch((name + " 1")::equals); }

        /** Как `/datapack enable|disable`: действует после перезапуска. */
        public void setEnabled(boolean enabled) {
            if (!isRequired()) {
                ask("srv datapack " + (enabled ? "1 " : "0 ") + name);
            }
        }
    }

    // --- ресурспак из server.properties ---

    default org.bukkit.packs.ResourcePack getServerResourcePack() {
        ChunkwakeServer server = (ChunkwakeServer) this;
        String url = server.getResourcePack();
        if (url.isEmpty()) {
            return null;
        }
        return Stub.of(org.bukkit.packs.ResourcePack.class, new ServerPack(
                java.util.UUID.nameUUIDFromBytes(url.getBytes(java.nio.charset.StandardCharsets.UTF_8)), url,
                server.getResourcePackHash(), server.getResourcePackPrompt(), server.isResourcePackRequired()));
    }

    record ServerPack(java.util.UUID id, String url, String hash, String prompt, boolean required) {
        public java.util.UUID getId() { return id; }
        public String getUrl() { return url; }
        public String getHash() { return hash.isEmpty() ? null : hash; }
        public String getPrompt() { return prompt; }
        public boolean isRequired() { return required; }
    }

    // --- карты исследователя ---

    private static ItemStack explorerMap(World world, Location at, org.bukkit.map.MapCursor.Type icon) {
        String id = WorldImpl.request(world, "srv explorer " + at.getBlockX() + " " + at.getBlockZ() + " "
                + icon.getKey()).trim();
        if (id.isEmpty()) {
            return null;
        }
        ItemStack map = new ItemStack(Material.FILLED_MAP);
        var meta = (org.bukkit.inventory.meta.MapMeta) map.getItemMeta();
        meta.setMapId(Integer.parseInt(id));
        map.setItemMeta(meta);
        return map;
    }

    default ItemStack createExplorerMap(World world, Location location,
            org.bukkit.generator.structure.StructureType type, org.bukkit.map.MapCursor.Type icon, int radius,
            boolean findUnexplored) {
        com.google.common.base.Preconditions.checkArgument(world != null && location != null && type != null
                && icon != null, "arguments cannot be null");
        var found = world.locateNearestStructure(location, type, radius, findUnexplored);
        return found == null ? null : explorerMap(world, found.getLocation(), icon);
    }

    @SuppressWarnings("deprecation")
    default ItemStack createExplorerMap(World world, Location location, org.bukkit.StructureType type, int radius,
            boolean findUnexplored) {
        com.google.common.base.Preconditions.checkArgument(world != null && type != null, "arguments cannot be null");
        com.google.common.base.Preconditions.checkArgument(type.getMapIcon() != null,
                "Cannot create explorer maps for StructureType %s", type.getName());
        Location found = world.locateNearestStructure(location, type, radius, findUnexplored);
        if (found == null) {
            throw new IllegalStateException("Cannot find a structure of type " + type.getName());
        }
        return explorerMap(world, found, type.getMapIcon());
    }
}
