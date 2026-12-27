package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;
import java.util.stream.Stream;
import net.minecraft.nbt.Tag;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.inventory.ItemStack;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Все {@code DataComponentTypes}: ванильное значение → Paper API → то же значение. */
class ComponentCodecTest {
    @BeforeAll
    static void server() {
        ItemMetaKindsTest.server();
    }

    /** Чего нет среди компонентов ванильных предметов. */
    private static final Map<String, String> SAMPLES = new LinkedHashMap<>();

    static {
        String[][] all = {
            {"damage", "5"}, {"repair_cost", "3"}, {"interact_animation", "{type:\"stab\",duration:9}"},
            {"unbreakable", "{}"}, {"custom_name", "{text:\"имя\",color:\"red\"}"},
            {"minimum_attack_charge", "0.5f"}, {"damage_type", "\"minecraft:arrow\""},
            {"lore", "[\"строка\",{text:\"вторая\",italic:1b}]"}, {"enchantments", "{\"minecraft:sharpness\":3}"},
            {"stored_enchantments", "{\"minecraft:mending\":1}"},
            {"can_place_on", "[{blocks:\"minecraft:stone\"}]"},
            {"can_break", "[{blocks:[\"minecraft:stone\",\"minecraft:dirt\"]}]"},
            {"custom_model_data", "{floats:[1.5f],flags:[1b],strings:[\"a\"],colors:[I;255]}"},
            {"tooltip_display", "{hide_tooltip:1b,hidden_components:[\"minecraft:enchantments\"]}"},
            {"enchantment_glint_override", "1b"}, {"intangible_projectile", "{}"},
            {"use_remainder", "{id:\"minecraft:bowl\",count:1}"},
            {"use_cooldown", "{seconds:1.5f,cooldown_group:\"test:group\"}"},
            {"tooltip_style", "\"test:style\""}, {"glider", "{}"}, {"dyed_color", "255"}, {"map_id", "7"},
            {"map_decorations", "{a:{type:\"minecraft:red_x\",x:1.0d,z:2.0d,rotation:3.0f}}"},
            {"charged_projectiles", "[{id:\"minecraft:arrow\",count:1}]"},
            {"bundle_contents", "[{id:\"minecraft:stone\",count:3}]"},
            {"potion_contents", "{potion:\"minecraft:swiftness\",custom_color:255,custom_effects:[{id:"
                    + "\"minecraft:speed\",amplifier:1b,duration:200,ambient:0b,show_particles:1b,show_icon:1b}]}"},
            {"potion_duration_scale", "0.25f"},
            {"suspicious_stew_effects", "[{id:\"minecraft:night_vision\",duration:100}]"},
            {"writable_book_content", "{pages:[{raw:\"страница\"}]}"},
            {"written_book_content", "{title:{raw:\"t\"},author:\"a\",generation:1,resolved:1b,pages:[{raw:\"p\"}]}"},
            {"trim", "{material:\"minecraft:gold\",pattern:\"minecraft:coast\"}"},
            {"instrument", "\"minecraft:ponder_goat_horn\""}, {"ominous_bottle_amplifier", "3"},
            {"provides_banner_patterns", "\"#minecraft:pattern_item/creeper\""},
            {"recipes", "[\"minecraft:stick\"]"},
            {"lodestone_tracker", "{target:{dimension:\"minecraft:overworld\",pos:[I;1,2,3]},tracked:0b}"},
            {"firework_explosion", "{shape:\"star\",colors:[I;255],fade_colors:[I;1],has_trail:1b,has_twinkle:1b}"},
            {"fireworks", "{flight_duration:2b,explosions:[{shape:\"burst\",colors:[I;255]}]}"},
            {"profile", "{name:\"Notch\"}"}, {"note_block_sound", "\"minecraft:block.anvil.use\""},
            {"banner_patterns", "[{pattern:\"minecraft:creeper\",color:\"red\"}]"}, {"base_color", "\"red\""},
            {"pot_decorations", "{back:{id:\"minecraft:brick\"},left:{id:\"minecraft:angler_pottery_sherd\"}}"},
            {"container", "[{slot:4,item:{id:\"minecraft:stone\",count:3}}]"},
            {"block_state", "{facing:\"north\"}"}, {"sulfur_cube_content", "{id:\"minecraft:stone\",count:1}"},
            {"container_loot", "{loot_table:\"minecraft:chests/simple_dungeon\",seed:5L}"},
            {"villager/variant", "\"minecraft:desert\""}, {"wolf/variant", "\"minecraft:ashen\""},
            {"wolf/sound_variant", "\"minecraft:big\""}, {"wolf/collar", "\"red\""}, {"fox/variant", "\"snow\""},
            {"salmon/size", "\"large\""}, {"parrot/variant", "\"blue\""}, {"tropical_fish/pattern", "\"kob\""},
            {"tropical_fish/base_color", "\"red\""}, {"tropical_fish/pattern_color", "\"red\""},
            {"mooshroom/variant", "\"brown\""}, {"rabbit/variant", "\"evil\""}, {"pig/variant", "\"minecraft:cold\""},
            {"pig/sound_variant", "\"minecraft:big\""}, {"cow/variant", "\"minecraft:cold\""},
            {"cow/sound_variant", "\"minecraft:moody\""}, {"chicken/variant", "\"minecraft:cold\""},
            {"chicken/sound_variant", "\"minecraft:picky\""}, {"frog/variant", "\"minecraft:cold\""},
            {"horse/variant", "\"creamy\""}, {"painting/variant", "\"minecraft:kebab\""},
            {"llama/variant", "\"white\""}, {"axolotl/variant", "\"blue\""},
            {"zombie_nautilus/variant", "\"minecraft:warm\""}, {"cat/variant", "\"minecraft:black\""},
            {"cat/sound_variant", "\"minecraft:royal\""}, {"cat/collar", "\"red\""}, {"sheep/color", "\"red\""},
            {"shulker/color", "\"red\""}, {"cushion/color", "\"red\""}, {"waxed", "{}"},
            {"sign_text_front", "{messages:[\"a\",\"b\",\"\",\"\"],color:\"red\",has_glowing_text:1b}"},
            {"sign_text_back", "{messages:[\"\",\"\",\"\",\"\"]}"},
        };
        for (String[] s : all) {
            SAMPLES.put("minecraft:" + s[0], s[1]);
        }
    }

    /** Что есть в API; остальные ключи реестра Paper тоже не переводит. */
    private static final java.util.Set<String> KEYS = new TreeSet<>();
    private static final java.util.Set<String> EMPTY = java.util.Set.of("{}", "[]", "0");

    @BeforeAll
    static void keys() throws IllegalAccessException {
        for (var field : DataComponentTypes.class.getFields()) {
            KEYS.add(((DataComponentType) field.get(null)).getKey().toString());
        }
    }

    private static DataComponentType type(String key) {
        return org.bukkit.Registry.DATA_COMPONENT_TYPE.get(NamespacedKey.fromString(key));
    }

    /** Значение через API предмета; ответ — компонент, записанный обратно. */
    @SuppressWarnings("unchecked")
    private static Tag through(DataComponentType type, Tag vanilla) {
        StackImpl.Data data = new StackImpl.Data();
        net.minecraft.nbt.CompoundTag components = new net.minecraft.nbt.CompoundTag();
        String key = type.getKey().toString();
        components.put(key, vanilla);
        ItemWire.read(components, data);
        ItemStack from = new StackImpl(Material.STONE, 1);
        ((StackImpl) from).replaceData(data);
        ItemStack to = new StackImpl(Material.DIRT, 1);
        if (type instanceof DataComponentType.Valued<?> valued) {
            Object value = from.getData(valued);
            assertTrue(value != null, "no value");
            to.setData((DataComponentType.Valued<Object>) valued, value);
        } else {
            assertTrue(from.hasData(type), "not set");
            to.setData((DataComponentType.NonValued) type);
        }
        return ItemWire.write(StackImpl.data(to)).get(key);
    }

    /** Ключи и числа ванильного значения, которых нет в нашем. */
    private static void missing(String at, JsonElement want, JsonElement have, List<String> out) {
        if (want.isJsonObject() && have.isJsonObject()) {
            want.getAsJsonObject().entrySet().forEach(e -> {
                JsonElement h = have.getAsJsonObject().get(e.getKey());
                if (h == null) {
                    out.add(at + "." + e.getKey() + "=" + e.getValue() + " lost");
                } else {
                    missing(at + "." + e.getKey(), e.getValue(), h, out);
                }
            });
        } else if (want.isJsonArray() && have.isJsonArray() && want.getAsJsonArray().size()
                == have.getAsJsonArray().size()) {
            for (int i = 0; i < want.getAsJsonArray().size(); i++) {
                missing(at + "[" + i + "]", want.getAsJsonArray().get(i), have.getAsJsonArray().get(i), out);
            }
        } else if (want.isJsonPrimitive() && have.isJsonPrimitive()) {
            var w = want.getAsJsonPrimitive();
            var h = have.getAsJsonPrimitive();
            boolean same = w.isString() || h.isString() ? w.getAsString().equals(h.getAsString())
                    : Math.abs(number(w) - number(h)) < 1e-6 * Math.max(1, Math.abs(number(w)));
            if (!same) {
                out.add(at + ": " + w + " -> " + h);
            }
        } else {
            out.add(at + ": " + want + " -> " + have);
        }
    }

    private static double number(com.google.gson.JsonPrimitive p) {
        return p.isBoolean() ? p.getAsBoolean() ? 1 : 0 : p.getAsDouble();
    }

    private static void check(String where, String key, Tag vanilla, List<String> bad) {
        DataComponentType type = type(key);
        if (type == null) {
            return;
        }
        try {
            Tag once = through(type, vanilla);
            missing(where + key, ItemWire.json(vanilla), ItemWire.json(once), bad);
            assertEquals(ItemWire.json(once), ItemWire.json(through(type, once)));
        } catch (Throwable t) {
            bad.add(where + key + ": " + t);
        }
    }

    @Test
    void everyTypeKeepsItsValue() throws Exception {
        TreeSet<String> seen = new TreeSet<>();
        List<String> bad = new ArrayList<>();
        SAMPLES.forEach((key, snbt) -> {
            assertTrue(type(key) != null, key);
            seen.add(key);
            check("", key, ItemWire.value(snbt), bad);
        });
        Path items = Stream.of("../../target/vanilla-cache/26.4.1", "../../target/debug/generated/26.4.1",
                "../../target/release/generated/26.4.1").map(p -> Path.of(p, "reports/minecraft/components/item"))
                .filter(Files::isDirectory).findFirst().orElseThrow();
        TreeSet<String> done = new TreeSet<>();
        try (Stream<Path> files = Files.list(items)) {
            for (Path file : files.sorted().toList()) {
                JsonObject all = JsonParser.parseString(Files.readString(file)).getAsJsonObject()
                        .getAsJsonObject("components");
                for (var e : all.entrySet()) {
                    // Одинаковые значения сотен предметов проверяются один раз; пустое
                    // значение — то же, что его нет.
                    if (KEYS.contains(e.getKey()) && !EMPTY.contains(e.getValue().toString()) && done.add(e.getKey() + e.getValue())) {
                        seen.add(e.getKey());
                        check(file.getFileName() + " ", e.getKey(), ItemNbtCodec.jsonToTag(e.getValue()), bad);
                    }
                }
            }
        }
        for (String key : KEYS) {
            // Значения этого типа ходят только пакетом: в NBT их нет.
            if (!key.equals("minecraft:map_post_processing") && !seen.contains(key)) {
                bad.add("no sample for " + key);
            }
        }
        assertTrue(bad.isEmpty(), () -> bad.size() + " bad:\n" + String.join("\n", bad.subList(0, Math.min(150, bad.size()))));
    }
}
