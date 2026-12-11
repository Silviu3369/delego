# How our applications depend on each other

Route Planner reads the open shipments from FreightDesk every five minutes; without FreightDesk it plans nothing.

Customer Portal shows customers the status of their shipments straight from FreightDesk.

Invoice Scanner posts every scanned supplier invoice into Ledgerline.

Insight Dashboards load nightly extracts from Ledgerline and from FreightDesk.

Label Printing takes its pick lists from StockPilot.

PayRoller imports the worked hours from Time Clock before each payroll.

Backup Manager copies the data of every server to HFX-BAK01 each night; a failed backup stops no running process.
