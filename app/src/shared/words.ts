/** Numbers and times as they are said in the window. */

export function count(number: number, one: string, many = `${one}s`): string {
  return `${number.toLocaleString("en")} ${number === 1 ? one : many}`;
}

export function timeLeft(seconds: number): string {
  if (seconds < 50) return "less than a minute left";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `about ${count(Math.max(1, minutes), "minute")} left`;
  return `about ${count(Math.round(minutes / 60), "hour")} left`;
}

/** As the system's own windows say it, by thousands. */
export function bytes(number: number): string {
  if (number >= 1e9) return `${(number / 1e9).toFixed(1)} GB`;
  return `${Math.round(number / 1e6)} MB`;
}

export function dollars(amount: number): string {
  return amount < 0.01 ? "less than $0.01" : `at most about $${amount.toFixed(2)}`;
}

export function day(seconds: number, now = new Date()): string {
  const date = new Date(seconds * 1000);
  const midnight = (of: Date) => new Date(of.getFullYear(), of.getMonth(), of.getDate()).getTime();
  const days = Math.round((midnight(now) - midnight(date)) / 86_400_000);
  if (days === 0) return "today";
  if (days === 1) return "yesterday";
  const isThisYear = date.getFullYear() === now.getFullYear();
  return date.toLocaleDateString("en-GB", {
    day: "numeric",
    month: "short",
    ...(!isThisYear && { year: "numeric" }),
  });
}
