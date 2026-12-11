# INC-0131: file server disk full

On 3 September the disk of HFX-FILE01 filled up, and Invoice Scanner and Document Archive stopped for two hours.

While Invoice Scanner was down, Invoicing went on by hand: supplier invoices were typed into Ledgerline.

We also found that Insight Dashboards read the scanned invoice images from Document Archive; their supplier cost page was empty that morning.

Resolution: old scans were moved to the archive disk, and a disk alert was added.
