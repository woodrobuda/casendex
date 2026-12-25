import pytest

from casendex.core import BadRequest
from casendex.money import fmt, fmt_qty, line_cents, to_cents, to_milli
from casendex.service import length_of_stay


@pytest.mark.parametrize("value,cents", [("0", 0), (0, 0), ("12.34", 1234), (15000, 1500000), ("0.1", 10),
                                         (None, 0), ("", 0)])
def test_to_cents(value, cents):
    assert to_cents(value, "x") == cents


@pytest.mark.parametrize("bad", ["-1", "1.234", "abc", "NaN", "Infinity", True, 0.1 + 0.2, "1e20"])
def test_to_cents_rejects(bad):
    with pytest.raises(BadRequest):
        to_cents(bad, "x")


def test_no_float_drift():
    # 0.1 + 0.2 style drift cannot occur: three items of 0.10 sum to exactly 0.30.
    assert sum(line_cents(1000, to_cents("0.10", "x")) for _ in range(3)) == 30
    assert line_cents(to_milli("2.5", "q"), to_cents("0.03", "c")) == 8  # 7.5 -> 8 half-up
    assert fmt(1234) == "12.34" and fmt(-5) == "-0.05" and fmt(None) is None
    assert fmt_qty(2500) == "2.5" and fmt_qty(1000) == "1"


def test_milli_rejects():
    for bad in ("-1", "0.0001", "x", True):
        with pytest.raises(BadRequest):
            to_milli(bad, "q")


def test_los_single_formula():
    from datetime import date
    assert length_of_stay("2026-01-10", "2026-01-14") == 4
    assert length_of_stay("2026-01-10", None, date(2026, 1, 14)) == 4  # same answer while open
    assert length_of_stay("2026-01-10", "2026-01-10") == 0
    assert length_of_stay("2026-01-10", None, date(2026, 1, 9)) == 0
