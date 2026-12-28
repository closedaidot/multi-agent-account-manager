// Compact an already-reported balance; never turn an unknown balance into zero.
export function compactExtraBalance(note: string | null): string | null {
  const match = (note ?? "").trim().match(/^(?:剩余|remaining)\s*:?\s*(.+)$/i);
  if (!match) return null;
  const amount = match[1]
    .replace(/\s*(?:个)?(?:词元|口令|代币|tokens?)\s*$/i, "")
    .replace(/(\d)\s+([亿万])/g, "$1$2")
    .trim();
  return /^\d[\d.,\s]*(?:亿|万|[kmb]|million|billion|thousand)?$/i.test(amount) ? amount : null;
}

export function displayRemainingPercent(value: number | null | undefined): string {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= 100
    ? String(Math.round(value)) + "%"
    : "—";
}
