package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Predicate;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.Tag;
import org.bukkit.inventory.ItemStack;

/**
 * Условия {@code [компонент=значение|!компонент,…]} из {@code ItemPredicateArgument}:
 * наличие и точное равенство компонента, отрицание, «или» через {@code |};
 * {@code count} — число предметов.
 */
final class ItemPredicates {
    private ItemPredicates() {
    }

    /** {@code null} — строка не разобрана. */
    static Predicate<ItemStack> parse(String text) {
        List<Predicate<ItemStack>> all = new ArrayList<>();
        for (String term : split(text, ',')) {
            Predicate<ItemStack> any = stack -> false;
            for (String one : split(term, '|')) {
                Predicate<ItemStack> test = test(one.trim());
                if (test == null) {
                    return null;
                }
                any = any.or(test);
            }
            all.add(any);
        }
        return stack -> all.stream().allMatch(p -> p.test(stack));
    }

    private static Predicate<ItemStack> test(String term) {
        if (term.startsWith("!")) {
            Predicate<ItemStack> test = test(term.substring(1).trim());
            return test == null ? null : test.negate();
        }
        int eq = term.indexOf('=');
        String name = (eq < 0 ? term : term.substring(0, eq)).trim();
        if (!name.matches("[a-z0-9_.:/-]+")) {
            return null;
        }
        String key = name.contains(":") ? name : "minecraft:" + name;
        if (eq < 0) {
            return stack -> components(stack).get(key) != null;
        }
        Tag wanted;
        try {
            wanted = ItemWire.value(term.substring(eq + 1).trim());
        } catch (RuntimeException wrong) {
            return null;
        }
        if (key.equals("minecraft:count")) {
            int count = (int) ItemWire.number(wanted);
            return stack -> stack.getAmount() == count;
        }
        // Через JSON: `5` и `5b` — одно значение, порядок ключей не важен.
        var json = ItemWire.json(wanted);
        return stack -> {
            Tag have = components(stack).get(key);
            return have != null && ItemWire.json(have).equals(json);
        };
    }

    private static CompoundTag components(ItemStack stack) {
        CompoundTag out = ItemData.defaults(stack.getType());
        CompoundTag patch = ItemWire.write(StackImpl.data(stack));
        for (String key : patch.keySet()) {
            if (key.startsWith("!")) {
                out.remove(key.substring(1));
            } else {
                out.put(key, patch.get(key));
            }
        }
        return out;
    }

    /** Разделитель верхнего уровня: внутри скобок и кавычек не действует. */
    private static List<String> split(String text, char by) {
        List<String> out = new ArrayList<>();
        int depth = 0;
        int from = 0;
        char quote = 0;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (quote != 0) {
                if (c == '\\') {
                    i++;
                } else if (c == quote) {
                    quote = 0;
                }
            } else if (c == '"' || c == '\'') {
                quote = c;
            } else if (c == '[' || c == '{') {
                depth++;
            } else if (c == ']' || c == '}') {
                depth--;
            } else if (c == by && depth == 0) {
                out.add(text.substring(from, i));
                from = i + 1;
            }
        }
        out.add(text.substring(from));
        return out;
    }
}
