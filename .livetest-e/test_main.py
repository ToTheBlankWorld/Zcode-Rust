from main import calculate_total

# Known bug: calculate_total currently SUBTRACTS instead of adding.
expected = 25
got = calculate_total([(10, 2), (5, 1)])
assert got == expected, f"expected {expected}, got {got}"
print("ALL TESTS PASS")
