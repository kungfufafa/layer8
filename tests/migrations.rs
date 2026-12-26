/// A migration runs against the schema of its own day. The app's kinds of items grow ahead of the
/// migrations that add their tables, so a migration that asked them would touch tables that don't exist
/// yet, on a fresh install and on an upgrade over several versions.
#[test]
fn migrations_name_their_tables_and_values_themselves() {
    for migration in std::fs::read_dir("database/migrations").expect("the migrations") {
        let path = migration.expect("a migration").path();
        let source = std::fs::read_to_string(&path).expect("the migration is readable");

        for asked in ["EntityType", "RelationType", "::META"] {
            assert!(!source.contains(asked), "{} asks the app for {asked}", path.display());
        }
    }
}
