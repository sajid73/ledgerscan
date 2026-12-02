/// Placeholder in the instruction text that the app replaces with the equipment numbers.
pub const EQUIPMENT_PLACEHOLDER: &str = "{{EQUIPMENT_LIST}}";

/// Fills the instruction with equipment numbers only (names, models and capacities are not needed for matching).
pub fn build_system_prompt(instruction: &str, equipment: &[String]) -> String {
    instruction.replace(EQUIPMENT_PLACEHOLDER, &equipment.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_is_replaced_with_numbers_only() {
        let p = build_system_prompt("Known:\n{{EQUIPMENT_LIST}}\nEnd", &["RST-4527".into(), "SC-145".into()]);
        assert_eq!(p, "Known:\nRST-4527\nSC-145\nEnd");
        assert_eq!(build_system_prompt("No placeholder", &["X".into()]), "No placeholder");
    }
}
