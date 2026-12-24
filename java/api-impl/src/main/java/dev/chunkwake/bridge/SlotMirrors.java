package dev.chunkwake.bridge;

import org.bukkit.inventory.ItemStack;

/**
 * Живые стопки слотов, как {@code CraftItemStack.asBukkitMirror}:
 * {@code getItemInMainHand().setAmount(n)} в Paper меняет сам инвентарь.
 *
 * <p>Наши предметы живут в Rust, поэтому стопка помнит свой слот и при правке
 * пишет его. Пишет, только пока в слоте лежит она же: после чужой записи
 * ({@link #detach}) или изменения слота сервером ссылка мертва. Иначе старая
 * ссылка возвращала бы предмет, которого в слоте уже нет.
 */
final class SlotMirrors {
    /** Доступ к слотам строками {@code предмет количество [json]}; пусто — {@code -}. */
    interface Port {
        String read(int slot);

        void write(int slot, String line);
    }

    private final Port port;
    private final StackImpl[] items;
    private final String[] lines;

    SlotMirrors(int size, Port port) {
        this.port = port;
        this.items = new StackImpl[size];
        this.lines = new String[size];
    }

    /** Стопка слота с содержимым {@code line}; пустой слот — {@code null}. */
    ItemStack get(int slot, String line) {
        synchronized (this) {
            if (items[slot] != null && line.equals(lines[slot])) {
                return items[slot].isEmpty() ? null : items[slot];
            }
            items[slot] = null;
        }
        if (line.isEmpty() || line.equals("-")) {
            return null;
        }
        StackImpl stack = (StackImpl) StackImpl.parse(line);
        if (stack.isEmpty()) {
            return null;
        }
        stack.onChange(changed -> changed(slot, changed));
        synchronized (this) {
            items[slot] = stack;
            lines[slot] = line;
        }
        return stack;
    }

    /** В слот кладут другую стопку: прежние ссылки больше им не управляют. */
    synchronized void detach(int slot) {
        items[slot] = null;
    }

    synchronized void detachAll() {
        java.util.Arrays.fill(items, null);
    }

    /** Замок не держим во время запросов к Rust: они могут вызвать события. */
    private void changed(int slot, StackImpl stack) {
        String seen;
        synchronized (this) {
            if (items[slot] != stack) {
                return;
            }
            seen = lines[slot];
        }
        if (!same(seen, port.read(slot))) {
            return;
        }
        String line = StackImpl.line(stack);
        port.write(slot, line == null ? "-" : line);
        // Порядок ключей JSON у Rust свой: запоминаем строку, которую он отдаёт.
        String now = port.read(slot);
        synchronized (this) {
            if (items[slot] == stack) {
                lines[slot] = now;
            }
        }
    }

    private static boolean same(String a, String b) {
        return a.equals(b) || blank(a) && blank(b);
    }

    private static boolean blank(String line) {
        return line.isEmpty() || line.equals("-");
    }
}
