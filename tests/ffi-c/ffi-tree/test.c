/*
 * The tree across the ABI: a directory and the key of a tree's root node in, entries out.
 *
 * What a caller leans on. A tree is the nodes it is made of, so a caller that has a directory inside
 * a Workspace and the key of a tree's root node is handed the entries the nodes project to; a key
 * with no node under it is a failure the caller is told about, and the entries of one tree are read
 * by index and released one by one. A path that is a position crosses as `entry` with the record it
 * pins: what that position targets, its `Uuid`, the version it pins, and the owner, description and
 * preference it carries. A path that is not a position answers empty for each of those.
 */

#define _POSIX_C_SOURCE 200809L

#include <stdlib.h>
#include <string.h>

#include "rorolala_ffi.h"

#include "harness.h"

/* The fixture paths and key the runner names in the environment. */
static const char *fixture(const char *name) {
    const char *value = getenv(name);
    return value == NULL ? "" : value;
}

/* Releases the error a failed tree read carried, whatever case it is. */
static void released(RorolalaResult answer) {
    if (answer.tag == RorolalaResult_Err && answer.payload != NULL) {
        free_rola_storage_error(answer.payload);
    }
}

/* The version the fixture's pinned file is recorded at, as hex. */
static const char pinned_file_version[] =
    "07070707070707070707070707070707"
    "07070707070707070707070707070707";

/* The version the fixture's pinned tree is recorded at, as hex. */
static const char pinned_tree_version[] =
    "08080808080808080808080808080808"
    "08080808080808080808080808080808";

int main(void) {
    const char *tree = fixture("ROLA_TREE");
    const char *workspace = fixture("ROLA_WORKSPACE");
    const char *key = fixture("ROLA_TREE_KEY");

    /* A directory no Workspace holds has no tree to read. */
    want(rola_tree_status("/nonexistent/rola/tree") == NULL,
         "a directory outside a Workspace has no tree status");

    /* The mark is the cheap question a listing asks about every directory it draws. */
    want(tree[0] != '\0' && rola_tree_is_tree(tree), "a directory with the mark is a tree");
    want(workspace[0] != '\0', "the runner names the fixture Workspace");
    if (workspace[0] != '\0') {
        want(!rola_tree_is_tree(workspace), "a Workspace's root is not a tree");
    }

    /* The id and the description are the data beside the mark, and both cross as fields. */
    RolaTreeMark *mark = rola_tree_mark(tree);
    want(mark != NULL, "a tree has a mark to read");
    if (mark != NULL) {
        char *id = rola_tree_mark_id(mark);
        want(id != NULL && strcmp(id, "tree-id") == 0, "a tree carries its id");
        free_string(id);

        want(rola_tree_mark_described(mark), "a staged description is marked as one");

        char *description = rola_tree_mark_description(mark);
        want(description != NULL && strcmp(description, "what the next version says") == 0,
             "the staged description crosses as data");
        free_string(description);

        free_rola_tree_mark(mark);
    }

    want(rola_tree_mark(workspace) == NULL,
         "a directory without the mark has no mark to read");

    /* The tree itself is read by the directory it is in and the key of its root node. */
    want(key[0] != '\0', "the runner names the fixture tree's root key");

    RorolalaResult read = rola_tree_structure(workspace, key);
    want(read.tag == RorolalaResult_Ok, "a tree reads back from its root key");
    if (read.tag == RorolalaResult_Ok) {
        RolaTreeEntries *entries = read.payload;
        want(entries != NULL, "the tree answers as a handle");

        if (entries != NULL) {
            want(rola_tree_entries_count(entries) == 5,
                 "the tree holds its files, the directory between them and two positions");

            int nested = 0;
            int executable = 0;
            int plain = 0;
            int pinned_file = 0;
            int pinned_tree = 0;
            for (uintptr_t at = 0; at < rola_tree_entries_count(entries); at++) {
                RolaTreeEntry *entry = rola_tree_entries_at(entries, at);
                if (entry == NULL) {
                    continue;
                }

                char *path = rola_tree_entry_path(entry);
                char *kind = rola_tree_entry_kind(entry);
                char *mode = rola_tree_entry_mode(entry);
                char *storage = rola_tree_entry_storage(entry);
                char *target = rola_tree_entry_target(entry);
                char *target_kind = rola_tree_entry_entry_target_kind(entry);
                char *uuid = rola_tree_entry_uuid(entry);
                char *version = rola_tree_entry_version(entry);
                char *owner = rola_tree_entry_owner(entry);
                char *description = rola_tree_entry_description(entry);
                char *preference = rola_tree_entry_preference(entry);

                if (path != NULL && strcmp(path, "art/b.psd") == 0) {
                    nested++;
                    if (kind != NULL && strcmp(kind, "file") == 0 && mode != NULL &&
                        strcmp(mode, "executable") == 0) {
                        executable++;
                    }
                }

                if (path != NULL && kind != NULL && strcmp(kind, "entry") == 0) {
                    if (strcmp(path, "pinned.psd") == 0) {
                        if (target_kind != NULL && strcmp(target_kind, "file") == 0 &&
                            uuid != NULL &&
                            strcmp(uuid, "00000000-0000-0000-0000-000000000007") == 0 &&
                            version != NULL && strcmp(version, pinned_file_version) == 0 &&
                            owner != NULL && strcmp(owner, "alice") == 0 &&
                            description != NULL &&
                            strcmp(description, "the pinned file") == 0 &&
                            preference != NULL && strcmp(preference, "maya-binary") == 0 &&
                            mode != NULL && mode[0] == '\0' && storage != NULL &&
                            storage[0] == '\0' && target != NULL && target[0] == '\0') {
                            pinned_file++;
                        }
                    } else if (strcmp(path, "pinned-tree") == 0) {
                        if (target_kind != NULL && strcmp(target_kind, "tree") == 0 &&
                            uuid != NULL &&
                            strcmp(uuid, "00000000-0000-0000-0000-000000000008") == 0 &&
                            version != NULL && strcmp(version, pinned_tree_version) == 0 &&
                            owner != NULL && strcmp(owner, "bob") == 0 &&
                            description != NULL &&
                            strcmp(description, "the pinned tree") == 0 && preference != NULL &&
                            strcmp(preference, "psd") == 0 && mode != NULL &&
                            mode[0] == '\0' && storage != NULL && storage[0] == '\0' &&
                            target != NULL && target[0] == '\0') {
                            pinned_tree++;
                        }
                    }
                }

                if (path != NULL && kind != NULL && strcmp(kind, "entry") != 0) {
                    if (target_kind != NULL && target_kind[0] == '\0' && uuid != NULL &&
                        uuid[0] == '\0' && version != NULL && version[0] == '\0' &&
                        owner != NULL && owner[0] == '\0' && description != NULL &&
                        description[0] == '\0' && preference != NULL && preference[0] == '\0') {
                        plain++;
                    }
                }

                free_string(path);
                free_string(kind);
                free_string(mode);
                free_string(storage);
                free_string(target);
                free_string(target_kind);
                free_string(uuid);
                free_string(version);
                free_string(owner);
                free_string(description);
                free_string(preference);
                free_rola_tree_entry(entry);
            }

            want(nested == 1, "the file under a directory is one of the entries");
            want(executable == 1, "the file under a directory keeps its mode");
            want(plain == 3, "a path that is not a position carries no record");
            want(pinned_file == 1, "a position pinning a file carries its record");
            want(pinned_tree == 1, "a position pinning a tree carries its record");

            free_rola_tree_entries(entries);
        }
    } else {
        released(read);
    }

    /* A key with no node under it is not a tree, and says so rather than answering nothing. */
    const char *missing =
        "blake3:2222222222222222222222222222222222222222222222222222222222222222";
    RorolalaResult absent = rola_tree_structure(workspace, missing);
    want(absent.tag == RorolalaResult_Err, "a key with no node under it is a failure");
    if (absent.tag == RorolalaResult_Err) {
        const RolaStorageError *error = absent.payload;
        want(error->tag == RolaStorageError_NotFound, "it is reported as NotFound");
        released(absent);
    }

    return finish();
}
