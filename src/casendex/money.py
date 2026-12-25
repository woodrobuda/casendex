"""Exact money and quantity handling: integer cents and integer thousandths (no floats)."""
from __future__ import annotations

from decimal import ROUND_HALF_UP, Decimal, InvalidOperation
from typing import Any

from .core import BadRequest

MAX_CENTS = 10**13  # $100 billion ceiling guards against absurd input


def to_cents(value: Any, field: str) -> int:
    if isinstance(value, bool):
        raise BadRequest(f"{field} must be an amount")
    if value is None or value == "":
        value = 0
    try:
        amount = Decimal(str(value).strip())
    except InvalidOperation as exc:
        raise BadRequest(f"{field} must be an amount") from exc
    if not amount.is_finite() or amount < 0:
        raise BadRequest(f"{field} must be a finite non-negative amount")
    if amount != amount.quantize(Decimal("0.01")):
        raise BadRequest(f"{field} must have at most 2 decimal places")
    cents = int(amount * 100)
    if cents > MAX_CENTS:
        raise BadRequest(f"{field} is too large")
    return cents


def to_milli(value: Any, field: str) -> int:
    """Quantity in thousandths (3 decimal places)."""
    if isinstance(value, bool):
        raise BadRequest(f"{field} must be a number")
    try:
        qty = Decimal(str(1 if value in (None, "") else value).strip())
    except InvalidOperation as exc:
        raise BadRequest(f"{field} must be a number") from exc
    if not qty.is_finite() or qty < 0:
        raise BadRequest(f"{field} must be a finite non-negative number")
    if qty != qty.quantize(Decimal("0.001")):
        raise BadRequest(f"{field} must have at most 3 decimal places")
    if qty > 10**9:
        raise BadRequest(f"{field} is too large")
    return int(qty * 1000)


def line_cents(quantity_milli: int, unit_cents: int) -> int:
    """quantity x unit cost, rounded half-up to the cent."""
    exact = Decimal(quantity_milli) * Decimal(unit_cents) / Decimal(1000)
    return int(exact.quantize(Decimal(1), rounding=ROUND_HALF_UP))


def fmt(cents: int | None) -> str | None:
    if cents is None:
        return None
    sign = "-" if cents < 0 else ""
    cents = abs(cents)
    return f"{sign}{cents // 100}.{cents % 100:02d}"


def fmt_qty(milli: int) -> str:
    text = f"{Decimal(milli) / Decimal(1000):f}"
    return text.rstrip("0").rstrip(".") if "." in text else text
