"""Exhaustive small instruction tables plus larger deterministic inputs."""
from itertools import product
from random import Random

def programs():
    for n in (1,2,3):
        targets=list(map(str,range(n)))
        ops=['r','t']+targets+[a+','+b for a,b in product(targets,repeat=2)]
        for table in product(ops,repeat=n):
            yield table
    yield ('1,2','3','3','0,4','t')
    rng=Random(43)
    for n in (8,32,128):
        for _ in range(12):
            # The next-label arm guarantees that all blocks are discovered.
            yield tuple([f"{i+1},{rng.randrange(n)}" for i in range(n-1)]+[rng.choice(['r','t','0'])])

if __name__=="__main__":
    for row in programs():
        print(' '.join(row))
