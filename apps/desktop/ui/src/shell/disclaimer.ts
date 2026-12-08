export const DISCLAIMER_STORAGE_KEY = "gfp.disclaimer.accepted.v1";

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export function defaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== "undefined" ? localStorage : null;
  } catch {
    return null;
  }
}

export function isDisclaimerAccepted(storage: StorageLike | null = defaultStorage()): boolean {
  try {
    return storage?.getItem(DISCLAIMER_STORAGE_KEY) === "1";
  } catch {
    return false;
  }
}

export function acceptDisclaimer(storage: StorageLike | null = defaultStorage()): void {
  try {
    storage?.setItem(DISCLAIMER_STORAGE_KEY, "1");
  } catch {
  }
}
