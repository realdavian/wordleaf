import type { KnownService } from "../core/types";

/** What tells services apart: the host, with its port when it is not the usual one. `null` while it is no address. */
export function placeOf(address: string): string | null {
  try {
    return new URL(address.trim()).host || null;
  } catch {
    return null;
  }
}

/** The service on the app's list that answers at this address. It compares texts and asks nobody. */
export function serviceAt(services: KnownService[], address: string): KnownService | null {
  const place = placeOf(address);
  if (place === null) return null;
  const isKnownBy = (known: string) =>
    known === place || (known.startsWith(".") && place.endsWith(known));
  return services.find(({ places }) => places.some(isKnownBy)) ?? null;
}

/** The address with what people leave out: how it begins, and the path of a service that the app knows. */
export function completed(address: string, services: KnownService[]): string {
  const typed = address.trim();
  if (typed === "") return "";
  const isHere = /^(localhost|127\.|\[::1\])/i.test(typed);
  const whole = /^[a-z]+:\/\//i.test(typed) ? typed : `${isHere ? "http" : "https"}://${typed}`;
  const service = serviceAt(services, whole);
  if (service === null || new URL(whole).pathname !== "/") return whole;
  const path = new URL(service.address).pathname;
  return path === "/" ? whole : new URL(whole).origin + path;
}
