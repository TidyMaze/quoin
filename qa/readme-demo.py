#!/usr/bin/env python3
"""Neutral demo file for the README screenshots: `python3 qa/readme-demo.py OUT_DIR` writes OUT_DIR/orders.csv (deterministic, 250 000 rows,
invented customers and products, no real data)."""
import csv, random, sys, datetime, os

out = sys.argv[1] if len(sys.argv) > 1 else "."
os.makedirs(out, exist_ok=True)
rng = random.Random(42)
first = ["Ada", "Bruno", "Chloé", "Dmitri", "Elena", "Farid", "Greta", "Hugo", "Ines", "Jonas", "Kenji", "Lucia", "Mateo", "Nadia", "Omar", "Priya", "Quentin", "Rosa", "Sven", "Tara"]
last = ["Almeida", "Bernard", "Castro", "Dubois", "Eriksen", "Fontaine", "Garcia", "Haddad", "Ivanov", "Jensen", "Kowalski", "Laurent", "Moreau", "Novak", "Okafor", "Petit", "Quinn", "Rossi", "Silva", "Tanaka"]
cities = ["Lyon", "Porto", "Gdansk", "Bergen", "Turin", "Ghent", "Seville", "Graz", "Cork", "Split"]
products = ["Desk lamp", "Notebook A5", "Ceramic mug", "Travel kettle", "Wool scarf", "Pocket atlas", "Brass compass", "Linen apron"]
status = ["shipped", "shipped", "shipped", "pending", "cancelled", "returned"]
start = datetime.date(2022, 1, 1)
with open(os.path.join(out, "orders.csv"), "w", newline="", encoding="utf-8") as f:
    w = csv.writer(f)
    w.writerow(["order_id", "customer", "city", "product", "quantity", "unit_price", "ordered_on", "status"])
    for i in range(250_000):
        w.writerow([1000 + i, f"{rng.choice(first)} {rng.choice(last)}", rng.choice(cities), rng.choice(products), rng.randint(1, 9),
                    f"{rng.uniform(4, 180):.2f}", (start + datetime.timedelta(days=rng.randint(0, 1095))).isoformat(), rng.choice(status) if rng.random() > 0.01 else ""])
