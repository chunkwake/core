package dev.chunkwake.bridge;

import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.ListIterator;
import java.util.Map;
import org.bukkit.Material;
import org.bukkit.inventory.ItemStack;

/**
 * Поиск, добавление и изъятие как в {@code CraftInventory}: всё идёт по
 * {@code getStorageContents()}; {@code contains/first/all(ItemStack)} требуют
 * точного равенства вместе с количеством, {@code removeItem} и
 * {@code containsAtLeast} — только похожести.
 */
public abstract class InventoryBase {
    public abstract int getSize();
    public abstract int getMaxStackSize();
    public abstract ItemStack getItem(int index);
    public abstract void setItem(int index, ItemStack item);
    public abstract ItemStack[] getContents();

    public ItemStack[] getStorageContents() {
        return getContents();
    }

    private static boolean empty(ItemStack stack) {
        return stack == null || stack.isEmpty();
    }

    private static <T> T notNull(T value, String what) {
        com.google.common.base.Preconditions.checkArgument(value != null, "%s cannot be null", what);
        return value;
    }

    public boolean isEmpty() {
        return Arrays.stream(getContents()).allMatch(InventoryBase::empty);
    }

    public int firstEmpty() {
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (empty(contents[i])) {
                return i;
            }
        }
        return -1;
    }

    public int first(Material material) {
        notNull(material, "Material");
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (!empty(contents[i]) && contents[i].getType() == material) {
                return i;
            }
        }
        return -1;
    }

    public int first(ItemStack item) {
        if (item == null) {
            return -1;
        }
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (!empty(contents[i]) && item.equals(contents[i])) {
                return i;
            }
        }
        return -1;
    }

    public boolean contains(Material material) {
        return first(material) >= 0;
    }

    public boolean contains(ItemStack item) {
        return first(item) >= 0;
    }

    /** Суммарное количество предметов типа. */
    public boolean contains(Material material, int amount) {
        notNull(material, "Material");
        if (amount <= 0) {
            return true;
        }
        for (ItemStack stack : getStorageContents()) {
            if (!empty(stack) && stack.getType() == material && (amount -= stack.getAmount()) <= 0) {
                return true;
            }
        }
        return false;
    }

    /** Число стопок, в точности равных {@code item}. */
    public boolean contains(ItemStack item, int amount) {
        if (item == null) {
            return false;
        }
        if (amount <= 0) {
            return true;
        }
        for (ItemStack stack : getStorageContents()) {
            if (!empty(stack) && item.equals(stack) && --amount <= 0) {
                return true;
            }
        }
        return false;
    }

    public boolean containsAtLeast(ItemStack item, int amount) {
        if (item == null) {
            return false;
        }
        if (amount <= 0) {
            return true;
        }
        for (ItemStack stack : getStorageContents()) {
            if (!empty(stack) && item.isSimilar(stack) && (amount -= stack.getAmount()) <= 0) {
                return true;
            }
        }
        return false;
    }

    public HashMap<Integer, ItemStack> all(Material material) {
        notNull(material, "Material");
        HashMap<Integer, ItemStack> out = new HashMap<>();
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (!empty(contents[i]) && contents[i].getType() == material) {
                out.put(i, contents[i]);
            }
        }
        return out;
    }

    public HashMap<Integer, ItemStack> all(ItemStack item) {
        HashMap<Integer, ItemStack> out = new HashMap<>();
        if (item != null) {
            ItemStack[] contents = getStorageContents();
            for (int i = 0; i < contents.length; i++) {
                if (!empty(contents[i]) && item.equals(contents[i])) {
                    out.put(i, contents[i]);
                }
            }
        }
        return out;
    }

    public HashMap<Integer, ItemStack> addItem(ItemStack... items) {
        notNull(items, "Items");
        for (ItemStack item : items) {
            notNull(item, "Item");
        }
        ItemStack[] contents = getStorageContents().clone();
        Map<Integer, ItemStack> changed = new LinkedHashMap<>();
        HashMap<Integer, ItemStack> left = new HashMap<>();
        for (int n = 0; n < items.length; n++) {
            ItemStack item = items[n];
            if (item.isEmpty()) {
                continue;
            }
            int rest = item.getAmount();
            int max = Math.min(item.getMaxStackSize(), getMaxStackSize());
            for (int i = 0; i < contents.length && rest > 0; i++) {
                if (!empty(contents[i]) && contents[i].getAmount() < max && item.isSimilar(contents[i])) {
                    int add = Math.min(rest, max - contents[i].getAmount());
                    contents[i] = contents[i].clone();
                    contents[i].setAmount(contents[i].getAmount() + add);
                    changed.put(i, contents[i]);
                    rest -= add;
                }
            }
            for (int i = 0; i < contents.length && rest > 0; i++) {
                if (empty(contents[i])) {
                    contents[i] = item.clone();
                    contents[i].setAmount(Math.min(rest, max));
                    changed.put(i, contents[i]);
                    rest -= contents[i].getAmount();
                }
            }
            if (rest > 0) {
                ItemStack stack = item.clone();
                stack.setAmount(rest);
                left.put(n, stack);
            }
        }
        changed.forEach(this::setItem);
        return left;
    }

    public HashMap<Integer, ItemStack> removeItem(ItemStack... items) {
        return remove(getStorageContents(), items);
    }

    /** Как {@link #removeItem}, но и из брони со второй рукой. */
    public HashMap<Integer, ItemStack> removeItemAnySlot(ItemStack... items) {
        return remove(getContents(), items);
    }

    private HashMap<Integer, ItemStack> remove(ItemStack[] slots, ItemStack[] items) {
        notNull(items, "Items");
        for (ItemStack item : items) {
            notNull(item, "Item");
        }
        ItemStack[] contents = slots.clone();
        Map<Integer, ItemStack> changed = new LinkedHashMap<>();
        HashMap<Integer, ItemStack> left = new HashMap<>();
        for (int n = 0; n < items.length; n++) {
            ItemStack item = items[n];
            int rest = item.getAmount();
            for (int i = 0; i < contents.length && rest > 0; i++) {
                if (!empty(contents[i]) && item.isSimilar(contents[i])) {
                    int take = Math.min(rest, contents[i].getAmount());
                    rest -= take;
                    if (take == contents[i].getAmount()) {
                        contents[i] = null;
                    } else {
                        contents[i] = contents[i].clone();
                        contents[i].setAmount(contents[i].getAmount() - take);
                    }
                    changed.put(i, contents[i]);
                }
            }
            if (rest > 0) {
                ItemStack stack = item.clone();
                stack.setAmount(rest);
                left.put(n, stack);
            }
        }
        changed.forEach(this::setItem);
        return left;
    }

    public void remove(Material material) {
        notNull(material, "Material");
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (!empty(contents[i]) && contents[i].getType() == material) {
                setItem(i, null);
            }
        }
    }

    public void remove(ItemStack item) {
        ItemStack[] contents = getStorageContents();
        for (int i = 0; i < contents.length; i++) {
            if (!empty(contents[i]) && contents[i].equals(item)) {
                setItem(i, null);
            }
        }
    }

    public void clear(int index) {
        setItem(index, null);
    }

    public ListIterator<ItemStack> iterator() {
        return iterator(0);
    }

    /** {@code set} итератора пишет прямо в слот ({@code InventoryIterator}). */
    public ListIterator<ItemStack> iterator(int index) {
        int start = index < 0 ? getSize() + index + 1 : index;
        return new ListIterator<>() {
            private int next = start;
            private int last = -1;

            @Override public boolean hasNext() { return next < getSize(); }

            @Override public ItemStack next() {
                if (!hasNext()) {
                    throw new java.util.NoSuchElementException();
                }
                last = next++;
                return getItem(last);
            }

            @Override public boolean hasPrevious() { return next > 0; }

            @Override public ItemStack previous() {
                if (!hasPrevious()) {
                    throw new java.util.NoSuchElementException();
                }
                last = --next;
                return getItem(last);
            }

            @Override public int nextIndex() { return next; }
            @Override public int previousIndex() { return next - 1; }

            @Override public void set(ItemStack item) {
                com.google.common.base.Preconditions.checkState(last >= 0, "next() was not called");
                setItem(last, item);
            }

            @Override public void add(ItemStack item) {
                throw new UnsupportedOperationException("Cannot add elements to an inventory");
            }

            @Override public void remove() {
                throw new UnsupportedOperationException("Cannot remove elements from an inventory");
            }
        };
    }
}
