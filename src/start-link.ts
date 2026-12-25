import { invoke } from "@tauri-apps/api/core";
import { accounts, availableWorkspaces } from "./cloud";

/**
 * The start link from WireCloud, from this side: `src-tauri/src/link.rs`
 * checks it and keeps the company it names until it is fetched here.
 */

export const LINK_EVENT = "link:open";

export const takeLinkedCompany = () => invoke<string | null>("link_take");

export type LinkedWorkspace =
  | { state: "found"; id: string }
  | { state: "notAdded"; name: string }
  | { state: "signIn" }
  | { state: "notFound" }
  | { state: "failed"; error: string };

/** Looks for the company's workspace in every account signed in through WireCloud. */
export async function linkedWorkspace(company: string): Promise<LinkedWorkspace> {
  const managed = accounts.filter((account) => account.managedBy);
  let error = "";
  let notAdded: LinkedWorkspace | undefined;
  for (const account of managed.filter((account) => account.signedIn)) {
    try {
      const options = await availableWorkspaces(account.id);
      const option = options.find((option) => option.wirecloudCompany === company);
      if (option?.added) return { state: "found", id: option.id };
      if (option) notAdded = { state: "notAdded", name: option.name };
    } catch (e) {
      error = String(e);
    }
  }
  if (notAdded) return notAdded;
  if (error) return { state: "failed", error };
  // The workspace may belong to an account that is signed out right now.
  if (!managed.length || managed.some((account) => !account.signedIn)) return { state: "signIn" };
  return { state: "notFound" };
}
