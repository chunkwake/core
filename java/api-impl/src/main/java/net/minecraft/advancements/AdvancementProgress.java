package net.minecraft.advancements;

import java.util.Map;

/** NMS {@code AdvancementProgress} (CraftEngine). */
public class AdvancementProgress {
    public AdvancementProgress() {
    }

    /** {@code AdvancementProgress.update(AdvancementRequirements)} (1.20.2+). */
    public void update(AdvancementRequirements requirements) {
    }

    public void update(AdvancementRequirements requirements,
            Map<String, CriterionProgress> progress) {
    }

    public void update(Map<String, CriterionProgress> progress, String[][] requirements) {
    }

    public boolean grantProgress(String criterion) {
        return false;
    }
}
