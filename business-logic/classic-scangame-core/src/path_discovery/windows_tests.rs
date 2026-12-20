use super::*;

#[test]
fn test_query_game_registry() {
    let result = query_game_registry("Fallout4", "", true);

    match result {
        Ok(path) => {
            assert!(path.is_absolute(), "Registry path should be absolute");
        }
        Err(GamePathError::RegistryNotFound) => {}
        Err(e) => {
            panic!("Unexpected error: {e}");
        }
    }
}

#[test]
fn test_get_documents_path_reports_host_registry_outcome() {
    match get_documents_path() {
        Ok(path) => {
            assert!(path.is_absolute(), "Documents path should be absolute");
        }
        Err(DocsPathError::RegistryError(message)) => {
            assert!(!message.is_empty(), "registry errors should retain context");
        }
        Err(e) => {
            panic!("Unexpected documents path error: {e}");
        }
    }
}
