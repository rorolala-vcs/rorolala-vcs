/*
 * The tree across the ABI: a directory and the key of a tree's root node in, entries out.
 *
 * What a caller leans on. A tree is the nodes it is made of, so a caller that has a directory inside
 * a Workspace and the key of a tree's root node is handed the entries the nodes project to; a key
 * with no node under it is a failure the caller is told about, and the entries of one tree are read
 * by index and released one by one.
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
            want(rola_tree_entries_count(entries) == 3,
                 "the tree holds its two files and the directory between them");

            int nested = 0;
            int executable = 0;
            for (uintptr_t at = 0; at < rola_tree_entries_count(entries); at++) {
                RolaTreeEntry *entry = rola_tree_entries_at(entries, at);
                if (entry == NULL) {
                    continue;
                }

                char *path = rola_tree_entry_path(entry);
                char *kind = rola_tree_entry_kind(entry);
                char *mode = rola_tree_entry_mode(entry);

                if (path != NULL && strcmp(path, "art/b.psd") == 0) {
                    nested++;
                    if (kind != NULL && strcmp(kind, "file") == 0 && mode != NULL &&
                        strcmp(mode, "executable") == 0) {
                        executable++;
                    }
                }

                free_string(path);
                free_string(kind);
                free_string(mode);
                free_rola_tree_entry(entry);
            }

            want(nested == 1, "the file under a directory is one of the entries");
            want(executable == 1, "the file under a directory keeps its mode");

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
