package net.momirealms.craftengine.proxy.bukkit.craftbukkit.entity;

/**
 * Совместимость с reflection-прокси CraftEngine. Обычно CraftEngine
 * генерирует реализацию этого интерфейса через ASM и ожидает конкретный класс
 * {@code org.bukkit.craftbukkit.entity.CraftEntity} с полем {@code entity}.
 * Chunkwake отдаёт сущности Bukkit через интерфейс, поэтому сгенерированный
 * геттер поля не привязывается. Эта реализация сохраняет публичный контракт и
 * работает через мост Bukkit/NMS.
 */
public interface CraftEntityProxy {
    CraftEntityProxy INSTANCE = new CraftEntityProxy() {
        @Override
        public Object getEntity(org.bukkit.entity.Entity entity) {
            if (entity instanceof org.bukkit.craftbukkit.entity.CraftEntity craft) {
                Object handle = craft.getHandle();
                if (handle != null) {
                    return handle;
                }
            }
            try {
                java.lang.reflect.Field field = entity.getClass().getDeclaredField("handle");
                field.setAccessible(true);
                return field.get(entity);
            } catch (ReflectiveOperationException ignored) {
                return null;
            }
        }

        @Override
        public void setEntity(org.bukkit.entity.Entity entity, Object value) {
            if (entity instanceof org.bukkit.craftbukkit.entity.CraftEntity craft) {
                craft.setHandle(value);
                return;
            }
            try {
                java.lang.reflect.Field field = entity.getClass().getDeclaredField("handle");
                field.setAccessible(true);
                field.set(entity, value);
            } catch (ReflectiveOperationException ignored) {
                // Реализация сущности Bukkit без изменяемого handle.
            }
        }

        @Override
        public Object getPersistentDataContainer(org.bukkit.entity.Entity entity) {
            return entity.getPersistentDataContainer();
        }
    };

    Object getEntity(org.bukkit.entity.Entity entity);

    void setEntity(org.bukkit.entity.Entity entity, Object value);

    Object getPersistentDataContainer(org.bukkit.entity.Entity entity);
}
